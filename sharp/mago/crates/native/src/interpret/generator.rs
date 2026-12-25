//! PHP's `Generator`: a call of a function that holds a `yield` gives one, and it runs the function from one `yield` to
//! the next. What the function holds between two is kept in the object's own fields, so it goes when the object does.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Once;

use sharp_runtime::compiled;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Visibility;
use sharp_runtime::names::Words;
use sharp_runtime::value::Reference;

use crate::eval::Console;
use crate::eval::ended;
use crate::eval::guarded;
use crate::eval::taken;
use crate::interpret::FRAME;
use crate::interpret::Fault;
use crate::interpret::Register;
use crate::interpret::Written;
use crate::interpret::run_frames;

/// The object's fields.
const PROGRAM: usize = 0;
const FUNCTION: usize = 1;
const STATUS: usize = 2;
/// Where the function goes on, or zero before it starts.
const AT: usize = 3;
/// The arguments before the function starts, and its values registers after.
const VALUES: usize = 4;
const WORDS: usize = 5;
const TRIES: usize = 6;
const KEY: usize = 7;
const CURRENT: usize = 8;
/// The register the value `send` gives goes in.
const SENT: usize = 9;
const NEXT_KEY: usize = 10;
const RETURNED: usize = 11;
/// Whether the function ran past its first `yield`, after which `rewind` is refused.
const PASSED: usize = 12;
const FIELDS: usize = 13;

const SUSPENDED: i64 = 0;
const RUNNING: i64 = 1;
const DONE: i64 = 2;

const METHODS: [&[u8]; 8] = [b"current", b"key", b"next", b"rewind", b"valid", b"send", b"throw", b"getReturn"];

/// What a run of a generator's function takes, and what a `yield` leaves.
#[derive(Default)]
pub(super) struct Suspension {
    pub at: usize,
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
}

thread_local! {
    /// Each program a generator was made in.
    static PROGRAMS: RefCell<Vec<Rc<Written>>> = RefCell::default();
}

fn kept(written: &Rc<Written>) -> i64 {
    PROGRAMS.with_borrow_mut(|programs| {
        let at = programs.iter().position(|held| Rc::ptr_eq(held, written)).unwrap_or_else(|| {
            programs.push(Rc::clone(written));

            programs.len() - 1
        });

        i64::try_from(at).unwrap_or(i64::MAX)
    })
}

/// What the table of names knows `Generator` by.
fn declared() -> u32 {
    static DECLARE: Once = Once::new();
    static DECLARED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    DECLARE.call_once(|| {
        names::declare_interpreted(b"Iterator", b"Traversable");
        let declared = names::declare_interpreted(b"Generator", b"Iterator");
        DECLARED.store(declared, std::sync::atomic::Ordering::Release);
        for (number, name) in METHODS.iter().enumerate() {
            let context = std::ptr::without_provenance::<c_void>(number);
            names::declare_method(b"Generator", name, run_method, context, Visibility::Public, b"Generator", true);
        }
    });

    DECLARED.load(std::sync::atomic::Ordering::Acquire)
}

/// The generator a call of the function gives.
pub(super) fn made(written: &Rc<Written>, function: usize, arguments: Vec<Mixed>) -> Mixed {
    // No compiled class has this place, and the mark of an unset variable takes the last number.
    let object = Reference::instance(u32::MAX - 1, declared(), FIELDS);
    let fields = [
        (PROGRAM, Mixed::Int(kept(written))),
        (FUNCTION, Mixed::Int(i64::try_from(function).unwrap_or(i64::MAX))),
        (STATUS, Mixed::Int(SUSPENDED)),
        (AT, Mixed::Int(0)),
        (VALUES, Mixed::Array(Array::from(arguments))),
        (NEXT_KEY, Mixed::Int(0)),
        (PASSED, Mixed::Bool(false)),
    ];
    for (at, value) in fields {
        // The object was just made with these fields.
        let _ = object.set_field(at, value);
    }

    Mixed::Object(object)
}

/// Whether the object is a generator.
pub(super) fn is_one(object: &Reference) -> bool {
    object.declared() == Some(declared())
}

fn field(object: &Reference, at: usize) -> Mixed {
    object.field(at).unwrap_or(Mixed::Null)
}

fn number(object: &Reference, at: usize) -> i64 {
    compiled::int(&field(object, at))
}

fn set(object: &Reference, at: usize, value: Mixed) -> Result<(), Fault> {
    object.set_field(at, value).ok_or(Fault::Form)
}

fn listed(value: &Mixed) -> Vec<Mixed> {
    let Mixed::Array(array) = value else {
        return Vec::new();
    };
    let mut held = Vec::with_capacity(array.len());
    let mut from = 0;
    while let Some((next, value)) = array.value_from(from) {
        held.push(value);
        from = next;
    }

    held
}

/// Throws PHP's exception of the class where the generator was called from.
fn refused(class: &[u8], message: &str) -> Fault {
    if names::raise(class, message) { Fault::Thrown } else { Fault::Uncatchable }
}

/// Runs the function from where it waits to its next `yield` or to its end. `sent` is what the `yield` it waits at gives,
/// and `thrown` what it throws there instead.
fn resume(object: &Reference, sent: Mixed, thrown: Option<Mixed>) -> Result<(), Fault> {
    match number(object, STATUS) {
        RUNNING => return Err(refused(b"Error", "Cannot resume an already running generator")),
        DONE => {
            return match thrown {
                Some(exception) if names::throw(exception.clone()) => Err(Fault::Thrown),
                Some(_) => Err(Fault::Uncatchable),
                None => Ok(()),
            };
        }
        _ => {}
    }
    let program = usize::try_from(number(object, PROGRAM)).map_err(|_| Fault::Form)?;
    let written = PROGRAMS.with_borrow(|programs| programs.get(program).cloned()).ok_or(Fault::Form)?;
    let function = usize::try_from(number(object, FUNCTION)).map_err(|_| Fault::Form)?;
    let code = written.functions.get(function).ok_or(Fault::Form)?;
    let at = usize::try_from(number(object, AT)).map_err(|_| Fault::Form)?;
    let mut words = vec![0i64; FRAME];
    let held = listed(&field(object, VALUES));
    let (arguments, mut values) = if at == 0 {
        (held, vec![Mixed::Null; code.values])
    } else {
        for (to, word) in words.iter_mut().zip(listed(&field(object, WORDS))) {
            *to = compiled::int(&word);
        }
        let mut values = held;
        let into = usize::try_from(number(object, SENT)).map_err(|_| Fault::Form)?;
        *values.get_mut(into).ok_or(Fault::Form)? = sent;
        (Vec::new(), values)
    };
    let tries = listed(&field(object, TRIES));
    let tries = tries
        .chunks_exact(2)
        .map(|pair| {
            let at = pair.first().map_or(0, compiled::int);
            let register = pair.get(1).map_or(0, compiled::int);
            Ok((usize::try_from(at)?, Register::try_from(register)?))
        })
        .collect::<Result<_, std::num::TryFromIntError>>()
        .map_err(|_| Fault::Form)?;
    let mut suspension = Suspension { at, tries, thrown, paused: None };
    // What it holds is out of the object while it runs.
    for held in [VALUES, WORDS, TRIES] {
        set(object, held, Mixed::Null)?;
    }
    set(object, STATUS, Mixed::Int(RUNNING))?;
    let nothing = Mixed::Null;
    let returned = run_frames(
        &written,
        function,
        arguments,
        &mut values,
        &mut words,
        Some(&mut suspension),
        (&[], &nothing),
        &mut Console,
    );
    let Some(paused) = suspension.paused.filter(|_| returned.is_ok()) else {
        set(object, STATUS, Mixed::Int(DONE))?;
        set(object, KEY, Mixed::Null)?;
        set(object, CURRENT, Mixed::Null)?;
        return set(object, RETURNED, returned?);
    };
    values.truncate(code.values);
    words.truncate(code.words);
    let key = paused.key.unwrap_or_else(|| Mixed::Int(number(object, NEXT_KEY)));
    if let Mixed::Int(given) = key
        && !paused.delegated
        && given >= number(object, NEXT_KEY)
    {
        set(object, NEXT_KEY, Mixed::Int(given.saturating_add(1)))?;
    }
    set(object, KEY, key)?;
    set(object, CURRENT, paused.value)?;
    set(object, SENT, Mixed::Int(i64::from(paused.into)))?;
    set(object, AT, Mixed::Int(i64::try_from(suspension.at).map_err(|_| Fault::Form)?))?;
    set(object, VALUES, Mixed::Array(Array::from(values)))?;
    set(object, WORDS, Mixed::Array(Array::from(words.into_iter().map(Mixed::Int).collect::<Vec<_>>())))?;
    let tries: Vec<_> = suspension
        .tries
        .into_iter()
        .flat_map(|(at, register)| [Mixed::Int(i64::try_from(at).unwrap_or(i64::MAX)), Mixed::Int(i64::from(register))])
        .collect();
    set(object, TRIES, Mixed::Array(Array::from(tries)))?;

    set(object, STATUS, Mixed::Int(SUSPENDED))
}

/// Runs the function to its first `yield`, where it has not started.
fn start(object: &Reference) -> Result<(), Fault> {
    if number(object, STATUS) == SUSPENDED && number(object, AT) == 0 {
        resume(object, Mixed::Null, None)?;
    }

    Ok(())
}

/// Goes on past the `yield` the function waits at.
fn advance(object: &Reference, sent: Mixed, thrown: Option<Mixed>) -> Result<(), Fault> {
    start(object)?;
    set(object, PASSED, Mixed::Bool(true))?;

    resume(object, sent, thrown)
}

fn method(object: &Reference, name: &[u8], argument: Mixed) -> Result<Mixed, Fault> {
    Ok(match name {
        b"current" => {
            start(object)?;
            field(object, CURRENT)
        }
        b"key" => {
            start(object)?;
            field(object, KEY)
        }
        b"valid" => {
            start(object)?;
            Mixed::Bool(number(object, STATUS) != DONE)
        }
        b"next" => {
            advance(object, Mixed::Null, None)?;
            Mixed::Null
        }
        b"send" => {
            advance(object, argument, None)?;
            field(object, CURRENT)
        }
        b"throw" => {
            advance(object, Mixed::Null, Some(argument))?;
            field(object, CURRENT)
        }
        b"rewind" => {
            start(object)?;
            if field(object, PASSED).to_bool() {
                return Err(refused(b"Exception", "Cannot rewind a generator that was already run"));
            }
            Mixed::Null
        }
        _ => {
            start(object)?;
            if number(object, STATUS) != DONE {
                return Err(refused(b"Exception", "Cannot get return value of a generator that hasn't returned"));
            }
            field(object, RETURNED)
        }
    })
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

        Ok(Words::new(method(&object, name, argument).map_err(Fault::message)?))
    });

    ended(returned)
}
