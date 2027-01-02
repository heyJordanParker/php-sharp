//! PHP's `eval`, and the `include` of a file while the program runs: the text runs in the interpreter.

use std::any::Any;
use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::ffi::c_void;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStrExt;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::panic::set_hook;
use std::panic::take_hook;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Once;
use std::time::SystemTime;

use mago_hash::HashMap;
use mago_hash::HashSet;

use sharp_runtime::console;
use sharp_runtime::handlers;
use sharp_runtime::library;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::mixed::borrowed;
use sharp_runtime::names;
use sharp_runtime::names::Kind;
use sharp_runtime::names::Member;
use sharp_runtime::names::Slot;
use sharp_runtime::names::Visibility;
use sharp_runtime::names::Words;
use sharp_runtime::reflection;
use sharp_runtime::statics;
use sharp_runtime::throw;
use sharp_runtime::value::Text;

use crate::interpret;
use crate::interpret::Prepared;
use crate::interpret::callable;
use crate::mir;
use crate::mir::FunctionId;
use crate::mir::Program;
use crate::mir::Type;
use crate::php;
use crate::php::Declaring;
use crate::php::Listed;
use crate::php::Made;
use crate::php::Script;

/// Runs `text` as PHP's `eval` does, writes what it prints to `output`, and gives what it returns.
///
/// # Errors
///
/// Returns the first construct that is not interpreted yet, or what ended the text early.
pub fn run(text: &[u8], output: &mut impl Write) -> Result<Mixed, Box<dyn std::error::Error>> {
    // The classes and functions the text declares are this run's own, as the tests of the interpreter, which share a
    // process, each declare `Bag` under another parent.
    let _names = names::Run::start();
    let script = lowered_script("eval", text)?;

    Ok(script_run(script, output)?.1)
}

/// Runs `text` as PHP's `eval` does where a method calls it.
///
/// `file` is what `__FILE__` gives in the text. The text reads and sets the variables `scope` holds by name, `this` is the method's object, or null, and `class` the
/// class the method is written in, or nothing.
///
/// # Errors
///
/// As `run`.
pub fn run_in(
    text: &[u8],
    file: &str,
    scope: &mut Array,
    this: Mixed,
    class: &[u8],
    output: &mut impl Write,
) -> Result<Mixed, Box<dyn std::error::Error>> {
    let prepared = prepare(lowered_script(file, text)?)?;
    interpret::enters(b"eval");

    Ok(prepared.evaluate_in(scope, this, class, output)?)
}

/// Which of PHP's constructs a text runs other code by.
#[derive(Clone, Copy)]
pub(crate) enum Runs {
    Eval,
    Include,
    Require,
}

/// Runs what a text's `eval`, `include` or `require` names, with the variables the text holds. It gives what that
/// returns, and leaves what it throws on its way out.
pub(crate) fn run_from_text(
    runs: Runs,
    run: &[u8],
    once: bool,
    file: &str,
    scope: &mut Array,
    this: Mixed,
    class: &[u8],
) -> Mixed {
    let returned = guarded(|| {
        if matches!(runs, Runs::Eval) {
            return run_in(run, file, scope, this, class, &mut Console);
        }
        let path = Path::new(OsStr::from_bytes(run));
        let runs_file = |prepared: &Prepared| {
            enters(matches!(runs, Runs::Require), once);
            prepared.evaluate_in(scope, this, class, &mut Console)
        };
        if let Some(found) = included(path, once, runs_file)? {
            return Ok(found);
        }
        let path = String::from_utf8_lossy(run);
        if matches!(runs, Runs::Require) {
            return Err(format!("require: no file at {path}").into());
        }
        names::warn(&format!("include({path}): Failed to open stream: No such file or directory"));

        Ok(Mixed::Bool(false))
    });
    // SAFETY: the words hold the one holder that was just written into them.
    unsafe { ended(returned.map(Words::new)).take() }
}

/// A text or a file that does not parse, with what PHP's `ParseError` says of it.
#[derive(Debug)]
struct Unparsed {
    message: String,
    file: String,
    line: i64,
}

impl std::fmt::Display for Unparsed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Unparsed {}

/// What a text's lowering asks the program it runs in.
const COMPILED: php::Compiled = php::Compiled {
    class: names::makes,
    interface: names::is_interface,
    declared: names::is_declared,
    writes: library::writes,
    declares: names::declares_variant,
};

fn lowered_script(file: &str, text: &[u8]) -> Result<Script, Box<dyn std::error::Error>> {
    php::lower_script(file, text, COMPILED).map_err(|refused| {
        let source = [b"<?php ", text].concat();
        unparsed(file, &source).map_or_else(|| refused.into(), Into::into)
    })
}

fn lowered_file(file: &str, source: &[u8]) -> Result<Script, Box<dyn std::error::Error>> {
    php::lower_file(file, source, COMPILED)
        .map_err(|refused| unparsed(file, source).map_or_else(|| refused.into(), Into::into))
}

fn unparsed(file: &str, source: &[u8]) -> Option<Unparsed> {
    let (message, line) = php::parse_error(file, source)?;

    Some(Unparsed { message, file: file.to_owned(), line })
}

fn slots(class: &mir::Class) -> Vec<Slot> {
    let slot = |(property, kind): (&mir::Property, &Type)| Slot {
        name: property.name.clone(),
        visibility: visibility_of(property.visibility),
        declared_by: property.declared_by.clone(),
        written: property.written.clone(),
        kind: match kind {
            Type::Mixed => Kind::Any,
            Type::Bool => Kind::Bool,
            Type::Int => Kind::Int,
            Type::Float => Kind::Float,
            Type::Text => Kind::String,
            Type::Array => Kind::Array,
            _ => Kind::Object,
        },
    };

    class.properties.iter().zip(&class.fields).map(slot).collect()
}

fn visibility_of(number: u8) -> Visibility {
    match number {
        1 => Visibility::Protected,
        2 => Visibility::Private,
        _ => Visibility::Public,
    }
}

fn prepare(script: Script) -> Result<Rc<Prepared>, String> {
    names::declare_library();
    let Script {
        classes,
        functions,
        declared,
        made,
        interfaces,
        traits,
        listed,
        methods,
        signatures,
        variables,
        shared,
        caught,
        attributes,
        described,
        later,
        later_functions,
    } = script;
    let program = Program { classes, functions, main: FunctionId(0), worker: None, facts: Vec::new(), acyclic: false };
    let mut prepared = Prepared::new(&program)?;
    prepared.binds(&program, variables, shared)?;
    prepared.catches(caught);
    let mut identities = vec![u32::MAX; program.classes.len()];
    for (name, above) in &interfaces {
        names::declare_interface(name, above);
    }
    let (then, made): (Vec<_>, Vec<_>) = made.into_iter().partition(|one| later.contains(&one.0));
    let (then_methods, methods): (Vec<_>, Vec<_>) = methods.into_iter().partition(|one| later.contains(&one.class));
    for (class, _, parent, above) in &made {
        if let (Some(identity), Some(held)) = (identities.get_mut(class.0), program.classes.get(class.0)) {
            *identity = names::declare_interpreted(&held.name, parent, above);
            names::declare_slots(&held.name, slots(held));
        }
    }
    for (identity, held) in identities.iter_mut().zip(&program.classes) {
        if held.above.iter().any(|name| name == b"Closure") {
            *identity = names::declare_interpreted(&held.name, b"", &held.above);
        }
    }
    prepared.declared_as(identities);
    for name in &traits {
        names::declare_trait(name);
    }
    for (class, method, signature) in &signatures {
        names::declare_signature(class, method, signature);
    }
    // A class declared as its statement runs has no members before then, which would make its name declared.
    let named_later =
        |class: &[u8]| later.iter().any(|id| program.classes.get(id.0).is_some_and(|held| held.name == class));
    let (then_listed, listed): (Vec<_>, Vec<_>) = listed.into_iter().partition(|held| named_later(&held.class));
    for held in listed {
        declare_listed(held);
    }
    let prepared = Rc::new(prepared);
    for held in attributes {
        let kind = held.kind.as_bytes();
        let (class, member, arguments) = (&held.class, &held.member, &held.arguments);
        reflection::declare_attribute(class, kind, member, held.index, &held.attribute, arguments);
    }
    for (name, text) in &described {
        reflection::describe(name, text);
    }
    declare(&prepared, declared);
    declare_classes(&prepared, &program, made, methods);
    if !later.is_empty() || !later_functions.is_empty() {
        let classes = declared_later(Rc::clone(&prepared), program, later, then, then_methods, then_listed);
        prepared.declares(declared_functions(Rc::clone(&prepared), later_functions, classes));
    }

    Ok(prepared)
}

/// What declares each function written inside another statement, whose numbers follow those of `classes`.
fn declared_functions(
    prepared: Rc<Prepared>,
    functions: Vec<(Vec<u8>, FunctionId)>,
    (count, classes): (usize, crate::interpret::Later),
) -> crate::interpret::Later {
    let declared = RefCell::new(HashSet::default());

    Box::new(move |at| {
        let Some(function) = at.checked_sub(count) else {
            return classes(at);
        };
        let (name, id) = functions.get(function)?;
        if !declared.borrow_mut().insert(function) {
            let shown = String::from_utf8_lossy(name);
            let message = format!("Cannot redeclare function {shown}()");
            assert!(names::raise(b"error", &message), "{message}");

            return None;
        }
        declare(&prepared, vec![(name.clone(), *id)]);

        None
    })
}

/// Declares the members reflection functions list.
fn declare_listed(held: Listed) {
    let member = |(name, visibility, declared_by)| Member { name, visibility: visibility_of(visibility), declared_by };
    let methods = held.methods.into_iter().map(member).collect();
    names::declare_members(&held.class, methods, held.statics.into_iter().map(member).collect());
}

/// What declares each class of `later` when its statement runs.
fn declared_later(
    prepared: Rc<Prepared>,
    program: Program,
    later: Vec<mir::ClassId>,
    made: Vec<Made>,
    methods: Vec<Declaring>,
    listed: Vec<Listed>,
) -> (usize, crate::interpret::Later) {
    let count = later.len();
    let declared = RefCell::new(HashSet::default());
    let listed = RefCell::new(listed);

    let declare: crate::interpret::Later = Box::new(move |at| {
        let class = *later.get(at)?;
        let held = program.classes.get(class.0)?;
        let (_, _, parent, above) = made.iter().find(|one| one.0 == class)?;
        if !declared.borrow_mut().insert(at) {
            let name = String::from_utf8_lossy(&held.name);
            let message = format!("Cannot declare class {name}, because the name is already in use");
            assert!(names::raise(b"error", &message), "{message}");

            return None;
        }
        let identity = names::declare_interpreted(&held.name, parent, above);
        names::declare_slots(&held.name, slots(held));
        let own = made.iter().filter(|one| one.0 == class).cloned().collect();
        let written = methods.iter().filter(|one| one.class == class).cloned().collect();
        declare_classes(&prepared, &program, own, written);
        let mut listed = listed.borrow_mut();
        if let Some(found) = listed.iter().position(|one| one.class == held.name) {
            declare_listed(listed.swap_remove(found));
        }

        Some((class.0, identity))
    });

    (count, declare)
}

fn declare_classes(prepared: &Rc<Prepared>, program: &Program, made: Vec<Made>, methods: Vec<Declaring>) {
    for (class, constructor, ..) in made {
        let Some(held) = program.classes.get(class.0) else {
            continue;
        };
        if let Some(constructor) = constructor {
            let maker = Maker {
                prepared: Rc::clone(prepared),
                class: class.0,
                fields: held.fields.len(),
                constructor: constructor.0,
            };
            names::declare_maker(&held.name, run_maker, kept(maker));
        }
    }
    for Declaring { class, name, function, visibility, instance, declared_by } in methods {
        let Some(held) = program.classes.get(class.0) else {
            continue;
        };
        let declared = Declared { prepared: Rc::clone(prepared), function: function.0 };
        let visibility = visibility_of(visibility);
        names::declare_method(&held.name, &name, run_declared, kept(declared), visibility, &declared_by, instance);
    }
}

fn script_run(script: Script, output: &mut impl Write) -> Result<(Rc<Prepared>, Mixed), String> {
    let prepared = prepare(script)?;
    let returned = prepared.evaluate(output)?;

    Ok((prepared, returned))
}

thread_local! {
    /// Each included file's instructions, kept until the file changes.
    static FILES: RefCell<HashMap<PathBuf, (SystemTime, Rc<Prepared>)>> = RefCell::default();
    /// The files included so far, which an `include_once` passes over.
    static INCLUDED: RefCell<HashSet<PathBuf>> = RefCell::default();
}

/// Runs the PHP file as `include` does, and gives what it returns, or none when no file is there. With `once`, a file
/// included before gives `true` and does not run again.
///
/// # Errors
///
/// Returns the first construct that is not interpreted yet, or what ended the file early.
pub fn include(path: &Path, once: bool, output: &mut impl Write) -> Result<Option<Mixed>, Box<dyn std::error::Error>> {
    // The file is the script, whose top-level variables are its globals.
    let before = statics::sharp_script_scope();
    let ran = included(path, once, |prepared| prepared.evaluate(output));
    let _ = statics::in_function(!before);

    ran
}

fn included(
    path: &Path,
    once: bool,
    run: impl FnOnce(&Prepared) -> Result<Mixed, String>,
) -> Result<Option<Mixed>, Box<dyn std::error::Error>> {
    let (Ok(full), Ok(changed)) = (path.canonicalize(), path.metadata().and_then(|file| file.modified())) else {
        return Ok(None);
    };
    if !INCLUDED.with_borrow_mut(|included| included.insert(full.clone())) && once {
        return Ok(Some(Mixed::Bool(true)));
    }
    let kept =
        FILES.with_borrow(|files| files.get(&full).filter(|kept| kept.0 == changed).map(|kept| Rc::clone(&kept.1)));
    let prepared = match kept {
        Some(prepared) => prepared,
        None => {
            let script = lowered_file(&full.to_string_lossy(), &std::fs::read(&full)?)?;
            let prepared = prepare(script)?;
            FILES.with_borrow_mut(|files| files.insert(full, (changed, Rc::clone(&prepared))));

            prepared
        }
    };

    Ok(Some(run(&prepared)?))
}

/// A function a text declares, as the table of names runs it.
struct Declared {
    prepared: Rc<Prepared>,
    function: usize,
}

/// Puts the functions a text declares in the table of names, where compiled code and other texts find them.
fn declare(prepared: &Rc<Prepared>, declared: Vec<(Vec<u8>, FunctionId)>) {
    for (name, function) in declared {
        let declared = Declared { prepared: Rc::clone(prepared), function: function.0 };
        names::declare_function(&name, run_declared, kept(declared));
    }
}

/// What makes an object of a class a text declares.
struct Maker {
    prepared: Rc<Prepared>,
    class: usize,
    fields: usize,
    constructor: usize,
}

/// What the table of names runs something with, which it holds for as long as the program runs.
fn kept<T>(held: T) -> *const c_void {
    std::ptr::from_ref::<T>(Box::leak(Box::new(held))).cast()
}

unsafe extern "C" fn run_maker(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: `prepare` gave the context, which is never freed.
    let maker = unsafe { &*context.cast::<Maker>() };
    let object = maker.prepared.instance(maker.class, maker.fields);
    // SAFETY: the caller gives `count` values, and one holder of each.
    let given = unsafe { taken(arguments, count) };
    let arguments = std::iter::once(object.clone()).chain(given).collect();
    let constructed = guarded(|| Ok(maker.prepared.call(maker.constructor, arguments, &mut Console)?));

    ended(constructed.map(|_| Words::new(object)))
}

/// The values a caller gives up.
///
/// # Safety
///
/// `arguments` points at `count` values, and the caller gives one holder of each.
pub(crate) unsafe fn taken(arguments: *const Words, count: usize) -> Vec<Mixed> {
    (0..count)
        .map(|at| {
            // SAFETY: the caller gives `count` values.
            let argument = unsafe { arguments.add(at) };
            // SAFETY: each is initialized.
            let words = unsafe { argument.read() };
            // SAFETY: the caller gives one holder of each.
            unsafe { words.take() }
        })
        .collect()
}

unsafe extern "C" fn run_declared(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: `declare` gave the context, which is never freed.
    let declared = unsafe { &*context.cast::<Declared>() };
    // SAFETY: the caller gives `count` values, and one holder of each.
    let arguments = unsafe { taken(arguments, count) };
    let returned = guarded(|| Ok(declared.prepared.call(declared.function, arguments, &mut Console)?));

    ended(returned.map(Words::new))
}

/// What an `eval` in compiled PHP calls. What the text prints goes where the program's own output goes.
///
/// `file` is the calling file and line, which `__FILE__` gives in the text.
/// `scope` holds an array of the caller's variables by name, which the text reads and sets. `this` is the caller's
/// object, or null. `class` is the class the calling code is written in and `called` the one `static` names there, each
/// empty outside a class.
///
/// # Safety
///
/// `scope` points at a value that holds an array.
///
/// # Panics
///
/// Panics where the text fails and the program has no compiled class of what that throws.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_eval(
    text: Text,
    file: Text,
    scope: *mut Words,
    this: Words,
    class: Text,
    called: Text,
) -> Words {
    // A text does not read what `static` names yet.
    drop(called);
    // SAFETY: the caller gives one holder of it.
    let this = unsafe { this.take() };
    let file = String::from_utf8_lossy(&file);
    let returned = run_with(scope, |scope| guarded(|| run_in(&text, &file, scope, this, &class, &mut Console)));

    ended(returned.map(Words::new))
}

/// What `Internal.includeGlobal` calls: an `include` whose top-level variables are the program's globals. It gives why
/// the file cannot be read, or nothing.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_include_global(path: ManuallyDrop<Text>) -> Text {
    let file = Path::new(OsStr::from_bytes(&path));
    match guarded(|| include(file, false, &mut Console)) {
        Ok(Some(_)) => Text::new(Vec::new()),
        Ok(None) => Text::new(format!("PhpGlobals.include: \"{}\" cannot be read", file.display()).into_bytes()),
        Err(error) => {
            ended(Err(error));

            Text::new(Vec::new())
        }
    }
}

/// What PHP's command line runs: a file, the code `-r` gives, or the standard input.
enum Given {
    File(PathBuf),
    Code(Vec<u8>),
    Standard,
}

/// PHP's command line as a program started by the name `php` reads it: each `-d` setting, what it runs, and the arguments
/// the script reads after its own name.
struct CommandLine {
    settings: Vec<Vec<u8>>,
    given: Given,
    script: Vec<Vec<u8>>,
}

impl CommandLine {
    fn read(arguments: &[Vec<u8>]) -> Result<Self, String> {
        let mut settings = Vec::new();
        let mut rest = arguments.iter().skip(1).peekable();
        while let Some(argument) = rest.next_if(|argument| argument.starts_with(b"-") && argument.as_slice() != b"-") {
            let mut option = |name: &[u8]| -> Result<Vec<u8>, String> {
                if argument.len() > 2 {
                    return Ok(argument[2..].to_vec());
                }

                rest.next()
                    .cloned()
                    .ok_or_else(|| format!("Option -{} requires an argument", String::from_utf8_lossy(name)))
            };
            match argument.get(1) {
                Some(b'd') => settings.push(option(b"d")?),
                Some(b'r') => {
                    let code = option(b"r")?;

                    return Ok(Self {
                        settings,
                        given: Given::Code(code),
                        script: after(rest, b"Standard input code"),
                    });
                }
                Some(b'f') => {
                    let file = option(b"f")?;

                    return Ok(Self { settings, script: after(rest, &file), given: Given::File(path(&file)) });
                }
                Some(b'-') if argument.len() == 2 => break,
                _ => return Err(format!("Unknown option {}", String::from_utf8_lossy(argument))),
            }
        }
        match rest.next() {
            Some(file) if file.as_slice() != b"-" => {
                Ok(Self { settings, script: after(rest, file), given: Given::File(path(file)) })
            }
            _ => Ok(Self { settings, script: after(rest, b"-"), given: Given::Standard }),
        }
    }
}

fn path(file: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(file))
}

/// The script's own name, then the arguments after it.
fn after<'argument>(rest: impl Iterator<Item = &'argument Vec<u8>>, name: &[u8]) -> Vec<Vec<u8>> {
    std::iter::once(name.to_vec()).chain(rest.cloned()).collect()
}

/// What a program started by the name `php` does in place of its `main`.
///
/// It runs as PHP's command line, with a file, `-r` code or the standard input, and each `-d` setting, and ends the
/// process as PHP does. It gives false for a program started by another name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_command_line() -> bool {
    let started = sharp_runtime::builtin::started_with();
    let named = started
        .first()
        .is_some_and(|program| Path::new(OsStr::from_bytes(program)).file_name() == Some("php".as_ref()));
    if !named {
        return false;
    }
    let line = match CommandLine::read(started) {
        Ok(line) => line,
        Err(why) => {
            console::write(|output| writeln!(output, "{why}"));

            ended_with(1)
        }
    };
    for setting in &line.settings {
        let (name, value) = match setting.iter().position(|byte| *byte == b'=') {
            Some(at) => (&setting[..at], &setting[at + 1..]),
            None => (setting.as_slice(), b"1".as_slice()),
        };
        let _ = sharp_runtime::ini::ini_set(name, value);
    }
    // PHP's command line gives the script its arguments as the globals `$argv` and `$argc`.
    let argv = line.script.iter().map(|argument| Mixed::String(Text::new(argument.clone()))).collect::<Vec<_>>();
    statics::set_global(b"argc", Mixed::Int(i64::try_from(argv.len()).unwrap_or_default()));
    statics::set_global(b"argv", Mixed::Array(Array::list(argv)));
    sharp_runtime::builtin::keep_script_arguments(line.script);
    let before = statics::sharp_script_scope();
    let ran = guarded(|| match line.given {
        Given::File(file) => match include(&file, false, &mut Console)? {
            Some(_) => Ok(true),
            None => {
                console::write(|output| writeln!(output, "Could not open input file: {}", file.display()));

                Ok(false)
            }
        },
        Given::Code(code) => {
            run_in(&code, "Command line code", &mut Array::new(), Mixed::Null, b"", &mut Console).map(|_| true)
        }
        Given::Standard => {
            let mut code = Vec::new();
            std::io::Read::read_to_end(&mut std::io::stdin(), &mut code)?;

            script_run(lowered_file("Standard input code", &code)?, &mut Console)?;

            Ok(true)
        }
    });
    let _ = statics::in_function(!before);
    let found = match ran {
        Ok(found) => found,
        Err(error) => {
            let _ = ended(Err(error));

            true
        }
    };
    if throw::throwing() {
        // SAFETY: what is thrown is an exception object.
        unsafe { throw::sharp_uncaught(throw::sharp_thrown().cast()) };
    }
    ended_with(i32::from(!found))
}

/// Ends the process with `status`, after what the program still writes.
#[expect(clippy::exit, reason = "PHP's command line ends the process with its status")]
fn ended_with(status: i32) -> ! {
    sharp_runtime::handlers::sharp_shutdown();

    std::process::exit(status)
}

/// What an `include` in compiled PHP calls, which gives `false` for a file that is not there. It takes what `sharp_eval`
/// takes after the path and `once`.
///
/// # Safety
///
/// As `sharp_eval`.
///
/// # Panics
///
/// As `sharp_eval`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_include(
    path: Text,
    once: bool,
    scope: *mut Words,
    this: Words,
    class: Text,
    called: Text,
) -> Words {
    drop(called);
    // SAFETY: the caller gives one holder of it.
    let this = unsafe { this.take() };

    let found = included_in(&path, false, once, scope, this, &class);

    ended(found.map(|found| Words::new(found.unwrap_or(Mixed::Bool(false)))))
}

/// What a function named by `(...)` in compiled PHP gives.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_callable(name: ManuallyDrop<Text>) -> Words {
    names::declare_library();

    Words::new(callable::made(vec![Mixed::String((*name).clone())], b""))
}

/// What a method named by `(...)` in compiled PHP gives, which calls it as the code of the class `from` may.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_callable_method(
    holder: &sharp_runtime::value::Slot,
    method: ManuallyDrop<Text>,
    from: ManuallyDrop<Text>,
) -> Words {
    let named = vec![(*borrowed(holder)).clone(), Mixed::String((*method).clone())];

    Words::new(callable::made(named, &from))
}

/// What `$value(...)` in compiled PHP gives, which calls the value as the code of the class `from` may.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_callable_value(value: &sharp_runtime::value::Slot, from: ManuallyDrop<Text>) -> Words {
    names::declare_library();

    Words::new(callable::made(vec![(*borrowed(value)).clone()], &from))
}

/// What `Closure::fromCallable($value)` in compiled PHP gives, which calls the value as the code of the class `from`
/// may. What that code may not call throws PHP's `TypeError`.
///
/// # Panics
///
/// Panics where the program has no compiled `TypeError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_closure_of(value: &sharp_runtime::value::Slot, from: ManuallyDrop<Text>) -> Words {
    names::declare_library();
    let value = (*borrowed(value)).clone();
    if !names::calling_from(&from, &from, || names::is_callable(&value)) {
        let message = format!("Failed to create closure from callable: {}", names::not_callable(&value));
        assert!(names::raise(b"TypeError", &message), "{message}");

        return Words::new(Mixed::Null);
    }

    Words::new(callable::made(vec![value], &from))
}

/// What a `require` in compiled PHP calls.
///
/// # Safety
///
/// As `sharp_eval`.
///
/// # Panics
///
/// As `sharp_eval`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_require(
    path: Text,
    once: bool,
    scope: *mut Words,
    this: Words,
    class: Text,
    called: Text,
) -> Words {
    drop(called);
    // SAFETY: the caller gives one holder of it.
    let this = unsafe { this.take() };
    let returned = included_in(&path, true, once, scope, this, &class).and_then(|found| {
        let missing = || format!("require: no file at {}", String::from_utf8_lossy(&path));

        Ok(Words::new(found.ok_or_else(missing)?))
    });

    ended(returned)
}

/// Says which of PHP's constructs runs the file about to start.
fn enters(requires: bool, once: bool) {
    interpret::enters(match (requires, once) {
        (false, false) => b"include",
        (false, true) => b"include_once",
        (true, false) => b"require",
        (true, true) => b"require_once",
    });
}

fn included_in(
    path: &[u8],
    requires: bool,
    once: bool,
    scope: *mut Words,
    this: Mixed,
    class: &[u8],
) -> Result<Option<Mixed>, Box<dyn std::error::Error>> {
    let path = Path::new(OsStr::from_bytes(path));
    run_with(scope, |scope| {
        guarded(|| {
            included(path, once, |prepared| {
                enters(requires, once);
                prepared.evaluate_in(scope, this, class, &mut Console)
            })
        })
    })
}

/// What compiled code gets from a text: its result, or nothing when it threw, which `sharp_thrown` then gives. A text
/// that is refused or fails throws too, so it ends the program only where no code catches that.
pub(crate) fn ended(returned: Result<Words, Box<dyn std::error::Error>>) -> Words {
    returned.unwrap_or_else(|error| {
        let thrown = throw::throwing()
            || match error.downcast_ref::<Unparsed>() {
                Some(unparsed) => raise_unparsed(unparsed),
                None => raise_failure(&error.to_string()),
            };
        assert!(thrown, "{error}");

        Words::default()
    })
}

/// Runs a text, and gives what stopped it in the runtime as its error.
pub(crate) fn guarded<T>(
    run: impl FnOnce() -> Result<T, Box<dyn std::error::Error>>,
) -> Result<T, Box<dyn std::error::Error>> {
    quiet_in_texts();
    GUARDED.set(GUARDED.get() + 1);
    let ran = catch_unwind(AssertUnwindSafe(run));
    GUARDED.set(GUARDED.get() - 1);

    ran.unwrap_or_else(|failure| Err(why(failure.as_ref()).into()))
}

/// What a panic of the runtime says.
pub(crate) fn why(failure: &(dyn Any + Send)) -> String {
    let written = failure.downcast_ref::<String>().map(String::as_str);
    let why = written.or_else(|| failure.downcast_ref::<&str>().copied());

    why.unwrap_or("The text stopped").to_owned()
}

thread_local! {
    /// How many texts the thread is in, whose panics are errors of the program and print nothing of their own.
    static GUARDED: Cell<usize> = const { Cell::new(0) };
}

/// Keeps a panic inside a text from printing, which the text's caller takes as PHP's error.
fn quiet_in_texts() {
    static SET: Once = Once::new();
    SET.call_once(|| {
        let printed = take_hook();
        set_hook(Box::new(move |panic| {
            if GUARDED.get() == 0 {
                printed(panic);
            }
        }));
    });
}

/// Throws what PHP throws for the failure to the compiled code that ran the text.
pub(crate) fn raise_failure(why: &str) -> bool {
    // What PHP compiles none of ends the run, which no `catch` takes.
    if why.starts_with("Fatal error: ") {
        console::write(|output| writeln!(output, "\n{why}"));
        handlers::exit(&Mixed::Int(255));

        return true;
    }
    let type_error = why.strip_prefix("TypeError: ");
    let operands = why.starts_with("Unsupported operand types") || why.starts_with("Illegal offset type");
    match type_error {
        Some(why) => names::raise(b"TypeError", why),
        None => names::raise(if operands { b"TypeError" } else { b"Error" }, why),
    }
}

/// Throws PHP's `ParseError` to the compiled code that ran the text.
fn raise_unparsed(Unparsed { message, file, line }: &Unparsed) -> bool {
    let file = Mixed::String(Text::new(file.as_bytes().to_vec()));
    let made = names::made(b"ParseError", message).map(|made| names::sited(made, file, Mixed::Int(*line)));

    made.is_some_and(names::throw)
}

/// Runs with the array the caller's scope holds, and puts back what it holds afterwards.
fn run_with<T>(scope: *mut Words, run: impl FnOnce(&mut Array) -> T) -> T {
    // SAFETY: the caller gives a value, and gets one back below.
    let words = unsafe { scope.read() };
    // SAFETY: the slot has one holder of its array.
    let mut array = match unsafe { words.take() } {
        Mixed::Array(array) => array,
        _ => Array::new(),
    };
    let ran = run(&mut array);
    // SAFETY: the slot is the caller's, whose holder was taken above.
    unsafe { scope.write(Words::new(Mixed::Array(array))) };

    ran
}

/// Standard output, or the innermost output buffer the program has started.
pub(crate) struct Console;

impl Write for Console {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        console::write(|output| output.write_all(bytes));

        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        console::write(|output| output.flush());

        Ok(())
    }
}
