//! ext/hash's `HashContext`, a digest being made in parts.

use std::cell::RefCell;
use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::hash::Algorithm;
use crate::hash::Running;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

struct Making {
    algorithm: Algorithm,
    running: Running,
    /// An HMAC's key, padded to a block and XORed with its inner pad.
    key: Option<Vec<u8>>,
}

struct Held {
    algorithm: &'static str,
    /// Nothing once `hash_final` ran.
    making: RefCell<Option<Making>>,
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"HashContext",
    table: &TABLE,
    make: construct,
    methods: &[(b"__debugInfo", debug_info)],
    statics: &[],
};

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let why = "Call to private HashContext::__construct() from global scope";
    assert!(names::raise(b"error", why), "{why}");

    Words::default()
}

unsafe extern "C" fn debug_info(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some(held) = values.first().and_then(held) else {
        panic!("a method of HashContext runs on its object");
    };
    let mut shown = Array::new();
    shown.insert(Key::Text(Text::new(b"algo".to_vec())), Mixed::String(Text::new(held.algorithm.into())));

    Words::new(Mixed::Array(shown))
}

fn held(value: &Mixed) -> Option<&Held> {
    match value {
        Mixed::Object(object) => object.held_by::<Held>(&TABLE),
        _ => None,
    }
}

fn object(algorithm: &'static str, making: Making) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, Held { algorithm, making: RefCell::new(Some(making)) }))
}

/// `clone` of a context that is still being made, or `None` for any other value.
pub(crate) fn cloned(value: &Mixed) -> Option<Mixed> {
    let held = held(value)?;
    let copy = held.making.borrow().as_ref()?.copy()?;

    Some(object(held.algorithm, copy))
}

impl Making {
    fn copy(&self) -> Option<Self> {
        let running = self.running.copy()?;

        Some(Self { algorithm: self.algorithm, running, key: self.key.clone() })
    }
}

/// The object `hash_init` gives, where `key` is an HMAC's.
pub(crate) fn begun(name: &'static str, algorithm: Algorithm, mut running: Running, key: Option<&[u8]>) -> Mixed {
    let key = key.map(|key| {
        let block = algorithm.block();
        let mut padded = if key.len() > block { algorithm.digest(&[key]) } else { key.to_vec() };
        padded.resize(block, 0);
        for byte in &mut padded {
            *byte ^= 0x36;
        }
        running.update(&padded);

        padded
    });

    object(name, Making { algorithm, running, key })
}

type Refused = (&'static [u8], String);

/// Runs `used` on the context a function is given first, where it is one that is still being made.
fn making<R>(
    a: &[Mixed],
    function: &str,
    used: impl FnOnce(&'static str, &mut Option<Making>) -> Option<R>,
) -> Result<R, Refused> {
    let refused =
        |why: String| (b"TypeError".as_slice(), format!("{function}(): Argument #1 ($context) must be {why}"));
    let value = a.first().unwrap_or(&Mixed::Null);
    let held = held(value).ok_or_else(|| refused(format!("of type HashContext, {} given", names::type_name(value))))?;

    used(held.algorithm, &mut held.making.borrow_mut())
        .ok_or_else(|| refused("a valid, non-finalized HashContext".to_owned()))
}

pub(crate) fn running(a: &[Mixed], function: &str, used: impl FnOnce(&mut Running)) -> Result<(), Refused> {
    making(a, function, |_, held| held.as_mut().map(|making| used(&mut making.running)))
}

pub(crate) fn finished(a: &[Mixed]) -> Result<Vec<u8>, Refused> {
    let Making { algorithm, running, key } = making(a, "hash_final", |_, held| held.take())?;
    let digest = running.finish();

    Ok(match key {
        // 0x6a turns the inner pad into the outer one.
        Some(key) => {
            let outer: Vec<u8> = key.iter().map(|byte| byte ^ 0x6a).collect();

            algorithm.digest(&[&outer, &digest])
        }
        None => digest,
    })
}

pub(crate) fn copied(a: &[Mixed]) -> Result<Mixed, Refused> {
    let (name, copy) = making(a, "hash_copy", |name, held| held.as_ref().map(|making| (name, making.copy())))?;
    let copy = copy.ok_or_else(|| (b"Error".as_slice(), "Cannot copy hash".to_owned()))?;

    Ok(object(name, copy))
}
