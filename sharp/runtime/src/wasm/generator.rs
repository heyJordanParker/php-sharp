//! PHP's `Generator` of a compiled method with `yield`. A native program runs the method on a stack of its own, which no
//! module has, so the compiler writes the method's body as a coroutine, as it does a PHP# method with `yield`. What the
//! body gives and is given crosses in [`MAIL`], which the other side reads right after the switch.

use std::any::Any;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;

use crate::classes::iterator;
use crate::compiled;
use crate::mixed::Mixed;
use crate::names;
use crate::names::Visibility;
use crate::names::Words;
use crate::throw;
use crate::value::Kept;
use crate::value::Key;
use crate::value::Reference;

/// The code of the program goes on with an exception it threw, which stands for its caller to take.
struct Thrown;

/// What crosses between a body and who runs it.
enum Mail {
    Nothing,
    /// What a `yield` gives: its key, or none where the keys count on, and its value. A `yield from` gives the keys of
    /// what it walks, which leave the count as it is.
    Yielded {
        key: Option<Mixed>,
        value: Mixed,
        delegated: bool,
    },
    /// What `send` gives the `yield` the body waits at.
    Sent(Mixed),
    /// What `throw` throws there.
    Thrown(Mixed),
}

thread_local! {
    static MAIL: Cell<Mail> = const { Cell::new(Mail::Nothing) };
}

/// The start of a coroutine's frame, as LLVM lays each out. One at its end has nothing to go on with.
#[repr(C)]
struct Frame {
    resume: Option<unsafe extern "C" fn(*mut Frame)>,
    destroy: unsafe extern "C" fn(*mut Frame),
}

/// The object of a body, as `llvm/coroutine.rs` of the compiler lays it out. Its release ends the body where it waits.
#[repr(C)]
struct Body {
    count: i64,
    table: i64,
    frame: *mut Frame,
    ran: u8,
    thrown: Cell<*const c_void>,
    source: *const c_void,
    /// What the body returned.
    value: Cell<Words>,
}

enum Stage {
    /// The method and what it takes.
    Called(Mixed, Vec<Mixed>),
    /// The object of its body.
    Waiting(Mixed),
    /// What it returned, or none where it threw.
    Done(Option<Mixed>),
}

struct Generator {
    stage: Stage,
    key: Mixed,
    current: Mixed,
    next_key: i64,
    /// Whether the method ran past its first `yield`, after which `rewind` is refused.
    passed: bool,
}

const METHODS: [&[u8]; 8] = [b"current", b"key", b"next", b"rewind", b"valid", b"send", b"throw", b"getReturn"];

/// What the table of names knows `Generator` by.
fn declared() -> u32 {
    static DECLARED: OnceLock<u32> = OnceLock::new();

    *DECLARED.get_or_init(|| {
        let declared = names::declare_interpreted(b"Generator", b"Iterator", &[]);
        // What the step threw stands for the loop to take.
        iterator::declare_generator(declared, |object, first| step(object, first).ok().flatten());
        for (number, name) in METHODS.iter().enumerate() {
            let context = std::ptr::without_provenance(number);
            names::declare_method(b"Generator", name, run_method, context, Visibility::Public, b"Generator", true);
        }

        declared
    })
}

fn refused(class: &[u8], message: &str) -> Thrown {
    assert!(names::raise(class, message), "{message}");

    Thrown
}

fn threw() -> Result<(), Thrown> {
    if throw::throwing() { Err(Thrown) } else { Ok(()) }
}

/// The generator an object of its class keeps.
fn kept(held: &mut dyn Kept) -> &mut Generator {
    let any: &mut dyn Any = held;

    any.downcast_mut::<Generator>().unwrap_or_else(|| panic!("an object of another class"))
}

/// Throws in the code that runs the value `throw` was given, which is a `Throwable`.
fn thrown(exception: Mixed) -> Thrown {
    assert!(names::throw(exception), "Generator::throw() takes a Throwable");

    Thrown
}

/// The value at the place.
///
/// # Safety
///
/// `held` points at one, whose holder this takes.
unsafe fn take(held: *const Words) -> Mixed {
    // SAFETY: the caller's contract above.
    let words = unsafe { held.read() };

    // SAFETY: as above.
    unsafe { words.take() }
}

/// Runs `used` on the generator, which is out of its object while its method runs.
fn with<T>(object: &Reference, used: impl FnOnce(&mut Generator) -> Result<T, Thrown>) -> Result<T, Thrown> {
    let Some((kept, mut held)) = object.kept().and_then(|kept| Some((kept, kept.take()?))) else {
        return Err(refused(b"Error", "Cannot resume an already running generator"));
    };
    let result = used(self::kept(held.as_mut()));
    kept.set(Some(held));

    result
}

/// Goes to the first entry, or past the one it waits at, and gives the entry there.
fn step(object: &Reference, first: bool) -> Result<Option<(Mixed, Mixed)>, Thrown> {
    with(object, |generator| {
        if first {
            if matches!(generator.stage, Stage::Done(_)) {
                return Err(refused(b"Exception", "Cannot traverse an already closed generator"));
            }
            generator.rewind()?;
        } else {
            generator.advance(Mail::Sent(Mixed::Null))?;
        }

        Ok(generator.entry())
    })
}

impl Generator {
    /// Runs the body from where it waits to its next `yield` or to its end, with what the `yield` it waits at is given.
    fn resume(&mut self, given: Mail) -> Result<(), Thrown> {
        let Stage::Waiting(Mixed::Object(object)) = &self.stage else {
            let Mail::Thrown(exception) = given else {
                return Ok(());
            };

            return Err(thrown(exception));
        };
        // SAFETY: the stage holds what the call of the body gave, its object.
        let body = unsafe { &*object.object_pointer().as_ptr().cast::<Body>() };
        let frame = body.frame;
        // SAFETY: the frame lives while its object does.
        let Some(resume) = (unsafe { (*frame).resume }) else {
            return Ok(());
        };
        MAIL.set(given);
        // SAFETY: the body waits, since the generator is out of its object while it runs.
        unsafe { resume(frame) };
        // SAFETY: as above.
        let ended = unsafe { (*frame).resume }.is_none();
        let thrown = body.thrown.replace(std::ptr::null());
        if !ended && let Mail::Yielded { key, value, delegated } = MAIL.replace(Mail::Nothing) {
            self.give(key, value, delegated);

            return Ok(());
        }
        // SAFETY: the slot of a body at its end holds a value, whose holder this takes.
        let returned = unsafe { body.value.replace(Words::new(Mixed::Null)).take() };
        (self.key, self.current) = (Mixed::Null, Mixed::Null);
        self.stage = Stage::Done(thrown.is_null().then_some(returned));
        if thrown.is_null() {
            return Ok(());
        }
        throw::sharp_raise(thrown);

        Err(Thrown)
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

    /// Runs the method to its first `yield`, where it has not started.
    fn start(&mut self) -> Result<(), Thrown> {
        if !matches!(self.stage, Stage::Called(..)) {
            return Ok(());
        }
        let Stage::Called(method, arguments) = std::mem::replace(&mut self.stage, Stage::Done(None)) else {
            return Ok(());
        };
        let body = names::call_value(&method, arguments).unwrap_or(Mixed::Null);
        threw()?;
        self.stage = Stage::Waiting(body);

        self.resume(Mail::Nothing)
    }

    /// Goes on past the `yield` the method waits at.
    fn advance(&mut self, given: Mail) -> Result<(), Thrown> {
        self.start()?;
        self.passed = true;

        self.resume(given)
    }

    fn rewind(&mut self) -> Result<(), Thrown> {
        self.start()?;
        if self.passed {
            return Err(refused(b"Exception", "Cannot rewind a generator that was already run"));
        }

        Ok(())
    }

    fn entry(&self) -> Option<(Mixed, Mixed)> {
        matches!(self.stage, Stage::Waiting(_)).then(|| (self.key.clone(), self.current.clone()))
    }

    fn returned(&mut self) -> Result<Mixed, Thrown> {
        self.start()?;
        match &self.stage {
            Stage::Done(Some(value)) => Ok(value.clone()),
            _ => Err(refused(b"Exception", "Cannot get return value of a generator that hasn't returned")),
        }
    }

    fn method(&mut self, name: &[u8], argument: Mixed) -> Result<Mixed, Thrown> {
        match name {
            b"current" => self.start().map(|()| self.current.clone()),
            b"key" => self.start().map(|()| self.key.clone()),
            b"valid" => self.start().map(|()| Mixed::Bool(self.entry().is_some())),
            b"next" => self.advance(Mail::Sent(Mixed::Null)).map(|()| Mixed::Null),
            b"send" => self.advance(Mail::Sent(argument)).map(|()| self.current.clone()),
            b"throw" if !names::is_a(&argument, b"Throwable") => {
                let given = names::type_name(&argument);

                Err(refused(
                    b"TypeError",
                    &format!("Generator::throw(): Argument #1 ($exception) must be of type Throwable, {given} given"),
                ))
            }
            b"throw" => self.advance(Mail::Thrown(argument)).map(|()| self.current.clone()),
            b"rewind" => self.rewind().map(|()| Mixed::Null),
            _ => self.returned(),
        }
    }
}

impl Kept for Generator {
    fn values(&mut self, seen: &mut dyn FnMut(&mut Mixed)) {
        seen(&mut self.key);
        seen(&mut self.current);
        match &mut self.stage {
            Stage::Called(method, arguments) => std::iter::once(method).chain(arguments).for_each(seen),
            Stage::Waiting(value) | Stage::Done(Some(value)) => seen(value),
            Stage::Done(None) => {}
        }
    }

    /// The body's own object runs its open `finally` as it is released.
    fn closes(&self) -> bool {
        false
    }

    fn close(&mut self) {}
}

unsafe extern "C" fn run_method(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    let name = METHODS.get(context.addr()).copied().unwrap_or(b"getReturn");
    let mut arguments = (0..count).map(|at| {
        // SAFETY: the caller gives `count` values.
        let argument = unsafe { arguments.add(at) };

        // SAFETY: and one holder of each.
        unsafe { take(argument) }
    });
    let (object, argument) = (arguments.next(), arguments.next().unwrap_or(Mixed::Null));
    arguments.for_each(drop);
    let Some(Mixed::Object(object)) = object else {
        panic!("A method of a `Generator` with no object");
    };

    Words::new(with(&object, |generator| generator.method(name, argument)).unwrap_or(Mixed::Null))
}

/// What a call of a compiled method with `yield` gives: a `Generator` that calls the body with the arguments.
///
/// # Safety
///
/// `body` and `arguments` each point at one value.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_generator(body: *const Words, arguments: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let [body, arguments] = [body, arguments].map(|held| unsafe { &*held }.value());
    let arguments = match arguments {
        Mixed::Array(arguments) => arguments.iter().map(|(_, value)| value).collect(),
        _ => Vec::new(),
    };
    let stage = Stage::Called(body, arguments);
    let generator = Generator { stage, key: Mixed::Null, current: Mixed::Null, next_key: 0, passed: false };

    Words::new(Mixed::Object(Reference::keeping(declared(), Box::new(generator))))
}

/// Keeps what a `yield` gives, right before the body stops. `key` is null for one that names none.
///
/// # Safety
///
/// `value` points at one value, and so does `key` where it is not null. This takes the holder of each.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_body_yields(key: *const Words, value: *const Words) {
    // SAFETY: the caller's contract above.
    let take = |held: *const Words| unsafe { take(held) };

    MAIL.set(Mail::Yielded { key: (!key.is_null()).then(|| take(key)), value: take(value), delegated: false });
}

/// What the `yield` the body stopped at gives, or null where it throws, which then stands for the body to take.
#[unsafe(no_mangle)]
extern "C" fn sharp_body_goes_on() -> Words {
    Words::new(match MAIL.replace(Mail::Nothing) {
        Mail::Sent(value) => value,
        Mail::Thrown(exception) => {
            thrown(exception);

            Mixed::Null
        }
        Mail::Nothing | Mail::Yielded { .. } => Mixed::Null,
    })
}

/// What a `yield from` walks.
enum Walked {
    Array(Mixed, usize),
    /// Another generator, which is given what this one is.
    Generator(Reference),
    /// An `Iterator`.
    Object(Mixed),
}

struct Delegate {
    walked: Walked,
    started: bool,
    returned: Mixed,
}

impl Kept for Delegate {
    fn values(&mut self, seen: &mut dyn FnMut(&mut Mixed)) {
        if let Walked::Array(held, _) | Walked::Object(held) = &mut self.walked {
            seen(held);
        }
        seen(&mut self.returned);
    }

    fn closes(&self) -> bool {
        false
    }

    fn close(&mut self) {}
}

impl Delegate {
    /// What the iterable gives at the next place, or none at its end.
    fn next(&mut self) -> Result<Option<(Mixed, Mixed)>, Thrown> {
        let started = std::mem::replace(&mut self.started, true);
        let given = MAIL.replace(Mail::Nothing);
        if let (Walked::Generator(object), true) = (&self.walked, started) {
            with(object, |generator| generator.advance(given))?;
        } else if let Mail::Thrown(exception) = given {
            return Err(thrown(exception));
        }
        match &mut self.walked {
            Walked::Array(Mixed::Array(array), position) => {
                let Some((next, key, value)) = array.entry_from(*position) else {
                    return Ok(None);
                };
                *position = next;

                Ok(Some((compiled::key_value(&key), value)))
            }
            Walked::Array(..) => Ok(None),
            Walked::Generator(object) => {
                let entry = with(object, |generator| generator.start().map(|()| generator.entry()))?;
                if entry.is_none() {
                    self.returned = with(object, Generator::returned)?;
                }

                Ok(entry)
            }
            Walked::Object(object) => {
                let call = |name: &[u8]| {
                    let given = names::invoke_method(name, vec![object.clone()], b"");

                    threw().map(|()| given)
                };
                call(if started { b"next" } else { b"rewind" })?;
                if !call(b"valid")?.to_bool() {
                    return Ok(None);
                }

                Ok(Some((call(b"key")?, call(b"current")?)))
            }
        }
    }
}

/// What walks the iterable of a `yield from`, or null where it is none, which then throws.
///
/// # Safety
///
/// `from` points at one value, whose holder this takes.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_body_delegates(from: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let mut from = unsafe { take(from) };
    let walked = loop {
        let class = names::class_of(&from, b"");
        match from {
            Mixed::Array(_) => break Walked::Array(from, 0),
            Mixed::Object(object) if object.declared() == Some(declared()) => break Walked::Generator(object),
            Mixed::Object(_) if names::has_method(&class, b"rewind") => break Walked::Object(from),
            Mixed::Object(_) if names::has_method(&class, b"getIterator") => {
                from = names::invoke_method(b"getIterator", vec![from], b"");
                if throw::throwing() {
                    return Words::new(Mixed::Null);
                }
            }
            _ => {
                refused(b"Error", "Can use \"yield from\" only with arrays and Traversables");

                return Words::new(Mixed::Null);
            }
        }
    };
    let delegate = Delegate { walked, started: false, returned: Mixed::Null };

    Words::new(Mixed::Object(Reference::keeping(declared(), Box::new(delegate))))
}

/// Gives a `yield from` its next entry, right before the body stops, and says whether there is one.
///
/// # Safety
///
/// `delegate` points at what [`sharp_body_delegates`] gave.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_body_delegate_next(delegate: *const Words) -> bool {
    // SAFETY: the caller's contract above.
    let delegate = unsafe { &*delegate }.value();
    let Some(Ok(Some((key, value)))) = with_delegate(&delegate, Delegate::next) else {
        return false;
    };
    MAIL.set(Mail::Yielded { key: Some(key), value, delegated: true });

    true
}

/// What a `yield from` gives at its end: what the generator returned, and else null.
///
/// # Safety
///
/// As [`sharp_body_delegate_next`].
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_body_delegate_end(delegate: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let delegate = unsafe { &*delegate }.value();
    let returned = with_delegate(&delegate, |delegate| std::mem::replace(&mut delegate.returned, Mixed::Null));

    Words::new(returned.unwrap_or(Mixed::Null))
}

fn with_delegate<T>(delegate: &Mixed, used: impl FnOnce(&mut Delegate) -> T) -> Option<T> {
    let Mixed::Object(object) = delegate else {
        return None;
    };
    let kept = object.kept()?;
    let mut held = kept.take()?;
    let any: &mut dyn Any = held.as_mut();
    let result = any.downcast_mut::<Delegate>().map(used);
    kept.set(Some(held));

    result
}
