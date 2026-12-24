//! A collection a compiled program puts into a value of any type, which becomes the PHP array PHP reads it as.

use std::mem::ManuallyDrop;

use crate::compiled::key;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::record::elements;
use crate::record::read;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Slot;
use crate::value::Text;

/// Writes the value of any type the value of the shape is, which takes no holder of it.
///
/// A shape is `i`, `f`, `b` or `s`, `L` then the elements' shape, `S` then the elements' shape, `M` then the keys' shape
/// and the values', or `?` then the shape of the `T`.
///
/// # Safety
///
/// `value` points at a value of the `shape` as compiled code holds it, `shape` at `length` bytes, and `out` at a slot
/// that holds nothing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_box(value: *const u8, shape: *const u8, length: usize, out: *mut Slot) {
    // SAFETY: the caller's contract above.
    let shape = unsafe { std::slice::from_raw_parts(shape, length) };
    // SAFETY: the caller's contract above.
    let held = unsafe { boxed(value, shape) };
    // SAFETY: the caller's contract above.
    unsafe { out.write(held.into_slot()) };
}

/// The value of the shape at `value`, as a value of any type.
///
/// # Safety
///
/// As [`sharp_box`].
#[must_use]
pub unsafe fn boxed(value: *const u8, shape: &[u8]) -> Mixed {
    match shape {
        // A `T?` that is not counted holds the value, then whether it is there.
        [b'?', held @ (b'i' | b'f' | b'b')] => {
            let there = if *held == b'b' { 1 } else { 8 };
            // SAFETY: the flag follows the value.
            let flag = unsafe { value.add(there) };
            // SAFETY: the flag is one byte.
            match unsafe { read::<u8>(flag) } {
                0 => Mixed::Null,
                // SAFETY: the value starts the `T?`.
                _ => unsafe { boxed(value, std::slice::from_ref(held)) },
            }
        }
        // SAFETY: a counted `T?` is the pointer a `T` is, null for none.
        [b'?', held @ ..] => match unsafe { read::<usize>(value) } {
            0 => Mixed::Null,
            // SAFETY: the caller's contract.
            _ => unsafe { boxed(value, held) },
        },
        // SAFETY: an `int` is an `i64`.
        [b'i', ..] => Mixed::Int(unsafe { read::<i64>(value) }),
        // SAFETY: a `float` is an `f64`.
        [b'f', ..] => Mixed::Float(unsafe { read::<f64>(value) }),
        // SAFETY: a `bool` is one byte.
        [b'b', ..] => Mixed::Bool(unsafe { read::<u8>(value) } != 0),
        // SAFETY: a `string` is a `Text`.
        [b's', ..] => Mixed::String(Text::clone(&*unsafe { read::<ManuallyDrop<Text>>(value) })),
        [b'L', element @ ..] => {
            // SAFETY: a `List` holds each element as its shape says.
            let (start, count, size) = unsafe { elements(value, element) };
            // SAFETY: each index is one the list has.
            let places = (0..count).map(|index| unsafe { start.add(index * size) });
            // SAFETY: each element has the shape.
            Mixed::Array(Array::list(places.map(|at| unsafe { boxed(at, element) })))
        }
        // PHP reads a `Set` as the list of its elements.
        [b'S', element @ ..] => {
            // SAFETY: a `Set` is a `Keyed`.
            let table = unsafe { read::<ManuallyDrop<Keyed>>(value) };
            // SAFETY: a key is held as the element's shape says.
            Mixed::Array(Array::list(table.iter().map(|(entry, _)| unsafe { boxed_key(entry, element) })))
        }
        [b'M', key_shape, held @ ..] => {
            // SAFETY: a `Map` is a `Keyed`.
            let table = unsafe { read::<ManuallyDrop<Keyed>>(value) };
            let mut array = Array::new();
            for (entry, slot) in table.iter() {
                // SAFETY: a key is held as its shape says.
                let name = unsafe { boxed_key(entry, std::slice::from_ref(key_shape)) };
                // SAFETY: a slot holds a value of the shape.
                array.insert(key(&name), unsafe { boxed(slot.as_ptr().cast(), held) });
            }

            Mixed::Array(array)
        }
        _ => Mixed::Null,
    }
}

/// A key of a `Map`, or an element of a `Set`, of the shape.
///
/// # Safety
///
/// The key is held as the shape says.
unsafe fn boxed_key(entry: &Key, shape: &[u8]) -> Mixed {
    let held = match entry {
        Key::Word(word) => std::ptr::from_ref(word).cast::<u8>(),
        Key::Text(text) => std::ptr::from_ref(text).cast(),
    };

    // SAFETY: the caller's contract above.
    unsafe { boxed(held, shape) }
}
