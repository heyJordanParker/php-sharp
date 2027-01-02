//! `foreach` over an object of a program's class that is PHP's `Iterator` or `IteratorAggregate`, which calls the
//! methods those interfaces name.

use std::sync::OnceLock;

use crate::classes::array_object;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Slot;

/// Goes to a generator's first entry, or past the one it waits at, and gives the entry there.
pub type Step = fn(&Reference, bool) -> Option<(Mixed, Mixed)>;

/// Gives the reference a generator waits at, or null once it has thrown that it yields none.
pub type Yielded = fn(&Reference) -> Mixed;

/// The number a generator's object says its class by, how one is stepped, and how its reference is taken.
static GENERATOR: OnceLock<(u32, Step, Yielded)> = OnceLock::new();

/// Says how a `foreach` walks a generator, which it does with no call by name.
pub fn declare_generator(class: u32, step: Step, yielded: Yielded) {
    let _ = GENERATOR.set((class, step, yielded));
}

/// What a compiled `yield` of a generator declared with `&` gives for a value that has no variable, after PHP's notice.
///
/// # Safety
///
/// `value`, `file` and `line` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_unreferenced(value: *const Words, file: *const Words, line: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let [value, file, line] = [value, file, line].map(|held| unsafe { &*held }.value());
    if let (Mixed::String(file), Mixed::Int(line)) = (&file, &line) {
        names::calling_at(file, *line, b"", b"", || {
            names::notice("Only variable references should be yielded by reference");
        });
    }

    Words::new(value)
}

/// The reference a compiled loop by reference takes from what it walks, or null where that is no generator.
///
/// # Safety
///
/// `walked`, `file` and `line` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_yielded(walked: *const Words, file: *const Words, line: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let [walked, file, line] = [walked, file, line].map(|held| unsafe { &*held }.value());
    if let Mixed::Object(walked) = walked
        && let Mixed::String(file) = file
        && let Mixed::Int(line) = line
        && let Some(&(class, _, yielded)) = GENERATOR.get()
        && walked.declared() == Some(class)
    {
        return Words::new(names::calling_at(&file, line, b"", b"", || yielded(&walked)));
    }

    Words::new(Mixed::Null)
}

fn has(value: &Mixed, method: &[u8]) -> bool {
    names::has_method(&names::class_of(value, b""), method)
}

fn call(value: &Mixed, method: &[u8]) -> Mixed {
    names::invoke_method(method, vec![value.clone()], &names::class_of(value, b""))
}

/// What a `foreach` walks in place of the value: what `getIterator` gives, down to one that has none. The objects
/// the runtime walks itself stay as they are.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_iterator(value: &Slot) -> Words {
    let mut walked = Mixed::clone(&borrowed(value));
    while let Mixed::Object(object) = &walked
        && object.properties().is_none()
        && array_object::array_of(object).is_none()
        && has(&walked, b"getIterator")
    {
        walked = call(&walked, b"getIterator");
    }

    Words::new(walked)
}

/// The entry an `Iterator` of the program gives after `from` turns, where the object is one.
pub(crate) fn walked(value: &Mixed, from: usize, keyed: bool) -> Option<Option<(usize, Option<Mixed>, Mixed)>> {
    if let Mixed::Object(object) = value
        && let Some(&(class, step, _)) = GENERATOR.get()
        && object.declared() == Some(class)
    {
        let entry = step(object, from == 0);

        return Some(entry.map(|(key, current)| (from + 1, keyed.then_some(key), current)));
    }
    if !has(value, b"valid") {
        return None;
    }
    let _ = call(value, if from == 0 { b"rewind" } else { b"next" });
    if !call(value, b"valid").to_bool() {
        return Some(None);
    }
    let current = call(value, b"current");
    // A loop takes the key as the iterator gives it, which may be no key of an array.
    let key = keyed.then(|| call(value, b"key"));

    Some(Some((from + 1, key, current)))
}
