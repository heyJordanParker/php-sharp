//! Zend/zend_builtin_functions.stub.php's `stdClass`, whose objects hold the properties the program gives them, in the
//! order it gave them, each under its name as text.

use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

pub const NAME: &[u8] = b"stdClass";

/// A new object with no property.
#[must_use]
pub fn new() -> Mixed {
    Mixed::Object(Reference::dynamic())
}

/// What `$object->name` reads, with PHP's warning where nothing holds the name.
#[must_use]
pub fn property(object: &Mixed, name: &Text) -> Mixed {
    let Mixed::Object(held) = object else {
        names::warn(&format!("Attempt to read property \"{}\" on {}", shown(name), names::type_name(object)));
        return Mixed::Null;
    };
    let shape = names::shape(held);
    let found = shape.as_ref().and_then(|shape| shape.properties.iter().find(|property| *property.name == **name));
    match found {
        Some(property) => property.value.clone(),
        None => {
            let class = shape.map_or_else(Vec::new, |shape| shape.class);
            names::warn(&format!("Undefined property: {}::${}", String::from_utf8_lossy(&class), shown(name)));
            Mixed::Null
        }
    }
}

/// Runs `$object->name = value`.
///
/// # Panics
///
/// Panics on an object whose class declares its properties, which is written by its class.
pub fn set_property(object: &Mixed, name: &Text, value: Mixed) {
    let Mixed::Object(held) = object else {
        let message = format!("Attempt to assign property \"{}\" on {}", shown(name), names::type_name(object));
        assert!(names::raise(b"Error", &message), "{message}");
        return;
    };
    let written = held.edit_properties(|properties| properties.insert(Key::Text(name.clone()), value));
    assert!(written, "a property of a declared class is written on a value of any type");
}

fn shown(name: &Text) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(name)
}

/// The properties of an object of this class, none for any other object.
pub(crate) fn properties(object: &Reference) -> Option<Array> {
    object.properties()
}

/// # Safety
///
/// `object` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property(object: *const Slot, name: ManuallyDrop<Text>) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });

    names::Words::new(property(&object, &name))
}

/// # Safety
///
/// `object` and `value` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_set(
    object: *const Slot,
    name: ManuallyDrop<Text>,
    value: *const Slot,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let (object, value) = unsafe { (borrowed(&*object), borrowed(&*value)) };
    set_property(&object, &name, Mixed::clone(&value));

    names::Words::default()
}
