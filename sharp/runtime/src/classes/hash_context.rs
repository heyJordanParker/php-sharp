//! ext/hash's `HashContext`, a digest being made in parts.

use std::cell::RefCell;
use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::hash::Algorithm;
use crate::hash::Running;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Making {
    algorithm: Algorithm,
    running: Running,
    /// An HMAC's key, padded to a block and XORed with its inner pad.
    key: Option<Vec<u8>>,
}

/// Nothing once `hash_final` ran.
struct Held {
    making: RefCell<Option<Making>>,
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"HashContext", table: &TABLE, make: construct, methods: &[], statics: &[] };

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let why = "Call to private HashContext::__construct() from global scope";
    assert!(names::raise(b"error", why), "{why}");

    Words::default()
}

fn object(making: Making) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, Held { making: RefCell::new(Some(making)) }))
}

/// The object `hash_init` gives, where `key` is an HMAC's.
pub(crate) fn begun(algorithm: Algorithm, mut running: Running, key: Option<&[u8]>) -> Mixed {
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

    object(Making { algorithm, running, key })
}

type Refused = (&'static [u8], String);

/// Runs `used` on the context a function is given first, where it is one that is still being made.
fn making<R>(a: &[Mixed], function: &str, used: impl FnOnce(&mut Option<Making>) -> Option<R>) -> Result<R, Refused> {
    let refused =
        |why: String| (b"TypeError".as_slice(), format!("{function}(): Argument #1 ($context) must be {why}"));
    let value = a.first().unwrap_or(&Mixed::Null);
    let held = match value {
        Mixed::Object(object) => object.held_by::<Held>(&TABLE),
        _ => None,
    };
    let held = held.ok_or_else(|| refused(format!("of type HashContext, {} given", names::type_name(value))))?;

    used(&mut held.making.borrow_mut()).ok_or_else(|| refused("a valid, non-finalized HashContext".to_owned()))
}

pub(crate) fn running(a: &[Mixed], function: &str, used: impl FnOnce(&mut Running)) -> Result<(), Refused> {
    making(a, function, |held| held.as_mut().map(|making| used(&mut making.running)))
}

pub(crate) fn finished(a: &[Mixed]) -> Result<Vec<u8>, Refused> {
    let Making { algorithm, running, key } = making(a, "hash_final", Option::take)?;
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
    let copy = making(a, "hash_copy", |held| {
        held.as_ref().map(|making| {
            let running = making.running.copy()?;

            Some(Making { algorithm: making.algorithm, running, key: making.key.clone() })
        })
    })?;

    copy.map(object).ok_or_else(|| (b"Error".as_slice(), "Cannot copy hash".to_owned()))
}
