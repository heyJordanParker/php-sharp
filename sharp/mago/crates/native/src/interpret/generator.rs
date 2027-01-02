//! PHP's `Generator`: a call of a function that holds a `yield` gives one, and it runs the function from one `yield` to
//! the next. The object keeps the function's registers between two.

use std::any::Any;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::rc::Rc;
use std::sync::Once;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use sharp_runtime::classes::fiber;
use sharp_runtime::classes::iterator;
use sharp_runtime::compiled;
use sharp_runtime::library::Interpreted;
use sharp_runtime::library::Running;
use sharp_runtime::library::interpreting;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Visibility;
use sharp_runtime::names::Words;
use sharp_runtime::shared::Shared;
use sharp_runtime::throw;
use sharp_runtime::value::Kept;
use sharp_runtime::value::Key;
use sharp_runtime::value::Reference;

use crate::eval::Console;
use crate::eval::ended;
use crate::eval::guarded;
use crate::eval::taken;
use crate::interpret::Fault;
use crate::interpret::Register;
use crate::interpret::Written;
use crate::interpret::run_frames;

const METHODS: [&[u8]; 8] = [b"current", b"key", b"next", b"rewind", b"valid", b"send", b"throw", b"getReturn"];

/// What a run of a generator's function takes, and what a `yield` leaves.
#[derive(Default)]
pub(super) struct Suspension {
    pub at: usize,
    /// The parameters the call that made the generator gave nothing.
    pub gaps: u64,
    /// Each open `try`: where it goes on, and the register that takes what it catches.
    pub tries: Vec<(usize, Register)>,
    /// What `throw` gives, which the function throws where it waits.
    pub thrown: Option<Mixed>,
    pub paused: Option<Paused>,
}

pub(super) struct Paused {
    /// The key the `yield` gives, or none where it counts on.
    pub key: Option<Mixed>,
    pub value: Mixed,
    pub into: Register,
    /// Whether a `yield from` gave the key, which leaves the count as it is.
    pub delegated: bool,
    /// Where the function goes on when the generator is dropped here, or `u32::MAX` where it just goes.
    pub dropped: u32,
}

struct Generator {
    /// The text's functions, or none for a compiled one.
    written: Option<Rc<Written>>,
    function: usize,
    stage: Stage,
    key: Mixed,
    current: Mixed,
    next_key: i64,
    /// Whether the function ran past its first `yield`, after which `rewind` is refused.
    passed: bool,
}

enum Stage {
    Waiting(Waiting),
    Compiled(Compiled),
    /// What the function returned, or none where it threw.
    Done(Option<Mixed>),
}

/// A compiled method with `yield`, which runs on a `Fiber`'s stack.
struct Compiled {
    fiber: Mixed,
    /// What the method takes, until it starts.
    arguments: Option<Vec<Mixed>>,
}

struct Waiting {
    /// Where the function goes on, or zero before it starts.
    at: usize,
    /// The arguments before it starts, and its values registers after.
    values: Vec<Mixed>,
    words: Vec<i64>,
    tries: Vec<(usize, Register)>,
    gaps: u64,
    /// The register the value `send` gives goes in.
    into: Register,
    dropped: u32,
}

/// What the table of names knows `Generator` by.
fn declared() -> u32 {
    static DECLARE: Once = Once::new();
    static DECLARED: AtomicU32 = AtomicU32::new(0);
    DECLARE.call_once(|| {
        let _ = names::declare_interpreted(b"Iterator", b"Traversable", &[]);
        let declared = names::declare_interpreted(b"Generator", b"Iterator", &[]);
        DECLARED.store(declared, Ordering::Release);
        // What the step threw stands for the loop to take.
        iterator::declare_generator(
            declared,
            |object, first| step(object, first).ok().flatten(),
            |object| reference(object).unwrap_or(Mixed::Null),
        );
        for (number, name) in METHODS.iter().enumerate() {
            let context = std::ptr::without_provenance::<c_void>(number);
            names::declare_method(b"Generator", name, run_method, context, Visibility::Public, b"Generator", true);
        }
    });

    DECLARED.load(Ordering::Acquire)
}

/// The generator a call of the function gives.
pub(super) fn made(written: &Rc<Written>, function: usize, arguments: Vec<Mixed>, gaps: u64) -> Mixed {
    let waiting =
        Waiting { at: 0, values: arguments, words: Vec::new(), tries: Vec::new(), into: 0, dropped: u32::MAX, gaps };
    let generator = Generator {
        written: Some(Rc::clone(written)),
        function,
        stage: Stage::Waiting(waiting),
        key: Mixed::Null,
        current: Mixed::Null,
        next_key: 0,
        passed: false,
    };

    Mixed::Object(Reference::keeping(declared(), Box::new(generator)))
}

/// Whether the object is a generator.
pub(super) fn is_one(object: &Reference) -> bool {
    object.declared() == Some(declared())
}

pub(super) fn is_in(value: &Mixed) -> bool {
    matches!(value, Mixed::Object(object) if is_one(object))
}

/// Throws PHP's exception of the class where the generator was called from.
fn refused(class: &[u8], message: &str) -> Fault {
    if names::raise(class, message) { Fault::Thrown } else { Fault::Uncatchable }
}

/// Runs `used` on the generator, which is out of its object while its function runs.
fn with<T>(object: &Reference, used: impl FnOnce(&mut Generator) -> Result<T, Fault>) -> Result<T, Fault> {
    let kept = object.kept().ok_or(Fault::Form)?;
    let Some(mut held) = kept.take() else {
        return Err(refused(b"Error", "Cannot resume an already running generator"));
    };
    let any: &mut dyn Any = held.as_mut();
    let result = any.downcast_mut::<Generator>().ok_or(Fault::Form).and_then(used);
    kept.set(Some(held));

    result
}

/// Goes to the first entry, or past the one it waits at, and gives the entry there.
pub(super) fn step(object: &Reference, first: bool) -> Result<Option<(Mixed, Mixed)>, Fault> {
    with(object, |generator| {
        if first {
            if matches!(generator.stage, Stage::Done(_)) {
                return Err(refused(b"Exception", "Cannot traverse an already closed generator"));
            }
            generator.rewind()?;
        } else {
            generator.advance(Mixed::Null, None)?;
        }

        Ok(generator.entry())
    })
}

/// The entry it waits at, which it runs to where it has not started.
pub(super) fn current(object: &Reference) -> Result<Option<(Mixed, Mixed)>, Fault> {
    with(object, |generator| {
        generator.start()?;

        Ok(generator.entry())
    })
}

/// The reference the generator waits at, which only one declared with `&` yields.
pub(super) fn reference(object: &Reference) -> Result<Mixed, Fault> {
    with(object, |generator| match Shared::of_value(&generator.current) {
        Some(_) => Ok(generator.current.clone()),
        None => Err(refused(
            b"Exception",
            "You can only iterate a generator by-reference if it declared that it yields by-reference",
        )),
    })
}

/// What reads the value a `yield` gave: what its reference holds, where it gave one.
fn read(given: &Mixed) -> Mixed {
    Shared::of_value(given).map_or_else(|| given.clone(), |reference| reference.get())
}

/// Gives the `yield` it waits at what the generator around it was given.
pub(super) fn delegate(object: &Reference, sent: Mixed, thrown: Option<Mixed>) -> Result<(), Fault> {
    with(object, |generator| generator.advance(sent, thrown))
}

/// What its function returned.
pub(super) fn returned(object: &Reference) -> Result<Mixed, Fault> {
    with(object, Generator::returned)
}

impl Generator {
    /// Runs the function from where it waits to its next `yield` or to its end. `sent` is what the `yield` it waits at
    /// gives, and `thrown` what it throws there instead.
    fn resume(&mut self, sent: Mixed, thrown: Option<Mixed>) -> Result<(), Fault> {
        if matches!(self.stage, Stage::Compiled(_)) {
            return self.switch(sent, thrown);
        }
        let written = self.written.clone().ok_or(Fault::Form)?;
        let Stage::Waiting(waiting) = &mut self.stage else {
            return match thrown {
                Some(exception) if names::throw(exception.clone()) => Err(Fault::Thrown),
                Some(_) => Err(Fault::Uncatchable),
                None => Ok(()),
            };
        };
        let code = written.functions.get(self.function).ok_or(Fault::Form)?;
        let mut values = std::mem::take(&mut waiting.values);
        let arguments = if waiting.at == 0 {
            std::mem::replace(&mut values, vec![Mixed::Null; code.values])
        } else {
            *values.get_mut(usize::from(waiting.into)).ok_or(Fault::Form)? = sent;
            Vec::new()
        };
        let mut words = std::mem::take(&mut waiting.words);
        words.resize(code.words, 0);
        let tries = std::mem::take(&mut waiting.tries);
        let mut suspension = Suspension { at: waiting.at, gaps: waiting.gaps, tries, thrown, paused: None };
        let nothing = Mixed::Null;
        let returned = run_frames(
            &written,
            self.function,
            arguments,
            &mut values,
            &mut words,
            Some(&mut suspension),
            (&[], &nothing),
            &mut Console,
        );
        match (returned, suspension.paused) {
            (Ok(_), Some(paused)) => {
                waiting.at = suspension.at;
                waiting.tries = suspension.tries;
                waiting.into = paused.into;
                waiting.dropped = paused.dropped;
                words.truncate(code.words);
                waiting.words = words;
                values.truncate(code.values);
                waiting.values = values;
                self.give(paused.key, paused.value, paused.delegated);
                Ok(())
            }
            (returned, _) => {
                (self.key, self.current) = (Mixed::Null, Mixed::Null);
                match returned {
                    Ok(value) => {
                        self.stage = Stage::Done(Some(value));
                        Ok(())
                    }
                    Err(fault) => {
                        self.stage = Stage::Done(None);
                        Err(fault)
                    }
                }
            }
        }
    }

    /// Keeps what a `yield` gives, whose key counts on where it names none.
    fn give(&mut self, key: Option<Mixed>, value: Mixed, delegated: bool) {
        let key = key.unwrap_or(Mixed::Int(self.next_key));
        if let Mixed::Int(given) = key
            && !delegated
            && given >= self.next_key
        {
            self.next_key = given.saturating_add(1);
        }
        (self.key, self.current) = (key, value);
    }

    /// As `resume`, for a compiled method: switches to its stack until it suspends or ends.
    fn switch(&mut self, sent: Mixed, thrown: Option<Mixed>) -> Result<(), Fault> {
        let Stage::Compiled(compiled) = &mut self.stage else {
            return Err(Fault::Form);
        };
        let Mixed::Object(running) = compiled.fiber.clone() else {
            return Err(Fault::Form);
        };
        let paused = match (compiled.arguments.take(), thrown) {
            (Some(arguments), None) => fiber::start_with(&running, arguments),
            (Some(_), Some(exception)) => {
                self.stage = Stage::Done(None);
                return Err(if names::throw(exception) { Fault::Thrown } else { Fault::Uncatchable });
            }
            (None, Some(exception)) => fiber::go_on_with(&running, exception, true),
            (None, None) => fiber::go_on_with(&running, sent, false),
        };
        if throw::throwing() {
            (self.key, self.current, self.stage) = (Mixed::Null, Mixed::Null, Stage::Done(None));

            return Err(Fault::Thrown);
        }
        if let Some(returned) = fiber::ended_with(&running) {
            (self.key, self.current, self.stage) = (Mixed::Null, Mixed::Null, Stage::Done(Some(returned)));

            return Ok(());
        }
        let Mixed::Array(paused) = paused else {
            return Err(Fault::Form);
        };
        let value = paused.get(&Key::Word(0)).ok_or(Fault::Form)?;
        let delegated = paused.get(&Key::Word(2)).is_some();
        self.give(paused.get(&Key::Word(1)), value, delegated);

        Ok(())
    }

    /// Runs the function to its first `yield`, where it has not started.
    fn start(&mut self) -> Result<(), Fault> {
        let unstarted = match &self.stage {
            Stage::Waiting(waiting) => waiting.at == 0,
            Stage::Compiled(compiled) => compiled.arguments.is_some(),
            Stage::Done(_) => false,
        };
        if unstarted {
            self.resume(Mixed::Null, None)?;
        }

        Ok(())
    }

    /// Goes on past the `yield` the function waits at.
    fn advance(&mut self, sent: Mixed, thrown: Option<Mixed>) -> Result<(), Fault> {
        self.start()?;
        self.passed = true;

        self.resume(sent, thrown)
    }

    fn rewind(&mut self) -> Result<(), Fault> {
        self.start()?;
        if self.passed {
            return Err(refused(b"Exception", "Cannot rewind a generator that was already run"));
        }

        Ok(())
    }

    fn entry(&self) -> Option<(Mixed, Mixed)> {
        matches!(self.stage, Stage::Waiting(_) | Stage::Compiled(_)).then(|| (self.key.clone(), read(&self.current)))
    }

    fn returned(&mut self) -> Result<Mixed, Fault> {
        self.start()?;
        match &self.stage {
            Stage::Done(Some(value)) => Ok(value.clone()),
            _ => Err(refused(b"Exception", "Cannot get return value of a generator that hasn't returned")),
        }
    }

    fn method(&mut self, name: &[u8], argument: Mixed) -> Result<Mixed, Fault> {
        Ok(match name {
            b"current" => {
                self.start()?;
                read(&self.current)
            }
            b"key" => {
                self.start()?;
                self.key.clone()
            }
            b"valid" => {
                self.start()?;
                Mixed::Bool(self.entry().is_some())
            }
            b"next" => {
                self.advance(Mixed::Null, None)?;
                Mixed::Null
            }
            b"send" => {
                self.advance(argument, None)?;
                read(&self.current)
            }
            b"throw" => {
                self.advance(Mixed::Null, Some(argument))?;
                read(&self.current)
            }
            b"rewind" => {
                self.rewind()?;
                Mixed::Null
            }
            _ => self.returned()?,
        })
    }
}

impl Kept for Generator {
    fn values(&mut self, seen: &mut dyn FnMut(&mut Mixed)) {
        seen(&mut self.key);
        seen(&mut self.current);
        match &mut self.stage {
            Stage::Waiting(waiting) => waiting.values.iter_mut().for_each(seen),
            Stage::Compiled(compiled) => {
                seen(&mut compiled.fiber);
                compiled.arguments.iter_mut().flatten().for_each(seen);
            }
            Stage::Done(Some(value)) => seen(value),
            Stage::Done(None) => {}
        }
    }

    fn closes(&self) -> bool {
        matches!(&self.stage, Stage::Waiting(waiting) if waiting.dropped != u32::MAX)
    }

    fn close(&mut self) {
        let Stage::Waiting(waiting) = &mut self.stage else {
            return;
        };
        waiting.at = waiting.dropped as usize;
        waiting.dropped = u32::MAX;
        // What it throws is on its way out to the code that dropped it.
        drop(catch_unwind(AssertUnwindSafe(|| self.resume(Mixed::Null, None))));
        // A `finally` that yields has no one to go on for.
        self.stage = Stage::Done(None);
    }
}

/// A generator dropped where a `finally` is open runs it.
impl Drop for Generator {
    fn drop(&mut self) {
        if self.closes() {
            self.close();
        }
    }
}

/// What a call of a compiled method with `yield` gives: a `Generator` that calls the body with the arguments.
///
/// # Safety
///
/// `body` and `arguments` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_generator(body: *const Words, arguments: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let [body, arguments] = [body, arguments].map(|held| unsafe { &*held }.value());
    let arguments = match arguments {
        Mixed::Array(arguments) => arguments.iter().map(|(_, value)| value).collect(),
        _ => Vec::new(),
    };
    let fiber = names::invoke_new(b"Fiber", vec![body]);
    let generator = Generator {
        written: None,
        function: 0,
        stage: Stage::Compiled(Compiled { fiber, arguments: Some(arguments) }),
        key: Mixed::Null,
        current: Mixed::Null,
        next_key: 0,
        passed: false,
    };

    Words::new(Mixed::Object(Reference::keeping(declared(), Box::new(generator))))
}

/// A compiled `yield`, which gives what `send` passes.
///
/// # Safety
///
/// `value` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_suspend(value: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    suspend(vec![unsafe { &*value }.value()])
}

/// A compiled `yield $key => $value`.
///
/// # Safety
///
/// `key` and `value` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_suspend_pair(key: *const Words, value: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let [key, value] = [key, value].map(|held| unsafe { &*held }.value());

    suspend(vec![value, key])
}

/// A compiled `yield from`, which gives each entry of the iterable as a `yield` of its own does, and then what the
/// iterable returned where it is a generator.
///
/// # Safety
///
/// `from` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_suspend_from(from: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let from = unsafe { &*from }.value();

    ended(guarded(|| Ok(Words::new(delegate_all(&from).map_err(Fault::message)?))))
}

/// Gives each entry of the value, whose keys stay its own.
fn delegate_all(from: &Mixed) -> Result<Mixed, Fault> {
    match from {
        Mixed::Object(object) if is_one(object) => {
            let mut entry = current(object)?;
            while let Some((key, held)) = entry {
                let sent = suspend_from(vec![held, key]);
                // What `throw` gave the generator around goes on to the one it delegates to.
                match names::thrown() {
                    Some(exception) => delegate(object, Mixed::Null, Some(exception))?,
                    None => delegate(object, sent, None)?,
                }
                entry = current(object)?;
            }

            returned(object)
        }
        Mixed::Object(_) if super::is_aggregate(from) => {
            let inner = names::invoke_method(b"getIterator", vec![from.clone()], b"");
            if throw::throwing() {
                return Ok(Mixed::Null);
            }

            delegate_all(&inner)
        }
        Mixed::Object(_) => {
            let call = |name: &[u8]| names::invoke_method(name, vec![from.clone()], b"");
            call(b"rewind");
            while !throw::throwing() && call(b"valid").to_bool() && !throw::throwing() {
                let key = call(b"key");
                let held = call(b"current");
                suspend_from(vec![held, key]);
                if throw::throwing() {
                    break;
                }
                call(b"next");
            }

            Ok(Mixed::Null)
        }
        Mixed::Array(array) => {
            let mut position = 0;
            while let Some((next, key, held)) = array.entry_from(position) {
                suspend_from(vec![held, compiled::key_value(&key)]);
                if throw::throwing() {
                    break;
                }
                position = next;
            }

            Ok(Mixed::Null)
        }
        _ => Err(refused(b"Error", "Can use \"yield from\" only with arrays and Traversables")),
    }
}

/// What a `yield from` gives: the value and the key, and a third part that says the key is the delegate's own.
fn suspend_from(mut paused: Vec<Mixed>) -> Mixed {
    paused.push(Mixed::Bool(true));
    let mut array = Array::new();
    for (at, part) in paused.into_iter().enumerate() {
        array.insert(Key::Word(at as i64), part);
    }

    // SAFETY: `pause` gives one holder of its value.
    unsafe { fiber::pause(Mixed::Array(array)).take() }
}

fn suspend(paused: Vec<Mixed>) -> Words {
    let mut array = Array::new();
    for (at, part) in paused.into_iter().enumerate() {
        array.insert(Key::Word(at as i64), part);
    }

    fiber::pause(Mixed::Array(array))
}

/// A call of `Generator::throw`, which a trace taken while it refuses its argument lists.
struct Throwing {
    object: Mixed,
    argument: Mixed,
}

impl Interpreted for Throwing {
    fn running(&self, into: &mut Vec<Running>) {
        let arguments = Array::list([self.argument.clone()]);
        into.push(Running {
            name: b"Generator::throw".as_slice().into(),
            file: b"".as_slice().into(),
            line: 0,
            instance: true,
            kept: Some((self.object.clone(), arguments)),
        });
    }
}

/// Refuses what is thrown into a generator and is no `Throwable`.
fn unthrowable(object: Reference, argument: Mixed) -> Fault {
    let given = names::type_name(&argument);
    let why = format!("Generator::throw(): Argument #1 ($exception) must be of type Throwable, {given} given");
    let call = Throwing { object: Mixed::Object(object), argument };

    interpreting(&call, || refused(b"TypeError", &why))
}

unsafe extern "C" fn run_method(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    let name = METHODS.get(context.addr()).copied().unwrap_or(b"getReturn");
    // SAFETY: the caller gives `count` values, and one holder of each.
    let mut arguments = unsafe { taken(arguments, count) }.into_iter();
    let object = arguments.next();
    let argument = arguments.next().unwrap_or(Mixed::Null);
    let returned = guarded(|| {
        let Some(Mixed::Object(object)) = object else {
            return Err("A method of a `Generator` with no object".into());
        };

        if name == b"throw" && !names::is_a(&argument, b"Throwable") {
            return Err(unthrowable(object, argument).message().into());
        }

        Ok(Words::new(with(&object, |generator| generator.method(name, argument)).map_err(Fault::message)?))
    });

    ended(returned)
}
