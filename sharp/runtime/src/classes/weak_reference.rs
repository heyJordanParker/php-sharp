//! Zend/zend_weakrefs.c's `WeakReference`, which names an object without holding it. Each object has one, and it gives
//! null once the object is freed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

/// The object a reference names, which the reference never holds.
struct Referent {
    key: u32,
    object: RefCell<Option<ManuallyDrop<Reference>>>,
}

thread_local! {
    /// The reference to each object that has one, by the object's number, which the list never holds.
    static REFERENCES: RefCell<HashMap<u32, ManuallyDrop<Reference>>> = RefCell::default();
}

static TABLE: Table = Table::built_in::<Box<Referent>>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"WeakReference",
    table: &TABLE,
    make: construct,
    methods: &[(b"get", get)],
    statics: &[(b"create", create)],
};

impl Drop for Referent {
    fn drop(&mut self) {
        if self.object.borrow().is_some() {
            // A thread that ends drops its references after its list of them.
            let _ = REFERENCES.try_with(|references| references.borrow_mut().remove(&self.key));
        }
    }
}

/// The same pointer to the object, which holds it no more than before.
fn unheld(object: &Reference) -> ManuallyDrop<Reference> {
    // SAFETY: the copy is dropped never, so it gives up no holder.
    ManuallyDrop::new(unsafe { std::ptr::read(object) })
}

/// Clears the reference to an object that is freed, by its number.
pub(crate) fn freed(number: u32) {
    let reference = REFERENCES.try_with(|references| references.borrow_mut().remove(&number)).ok().flatten();
    if let Some(referent) = reference.as_ref().and_then(|reference| reference.held_by::<Box<Referent>>(&TABLE)) {
        referent.object.borrow_mut().take();
    }
}

/// The one reference to the value, or null once PHP's `TypeError` for a value that is no object is thrown.
fn reference_to(value: &Mixed) -> Mixed {
    let Mixed::Object(object) = value else {
        let message = format!(
            "WeakReference::create(): Argument #1 ($object) must be of type object, {} given",
            names::type_name(value)
        );
        assert!(names::raise(b"typeerror", &message), "{message}");

        return Mixed::Null;
    };
    let key = object.watch();
    let found = REFERENCES.with(|references| references.borrow().get(&key).map(|held| Reference::clone(held)));
    let reference = found.unwrap_or_else(|| {
        let referent = Box::new(Referent { key, object: RefCell::new(Some(unheld(object))) });
        let made = Reference::built_in(&TABLE, referent);
        REFERENCES.with(|references| references.borrow_mut().insert(key, unheld(&made)));

        made
    });

    Mixed::Object(reference)
}

/// A `WeakReference` to the object, as `WeakReference::create` gives it.
pub(crate) fn to(object: &Reference) -> Mixed {
    reference_to(&Mixed::Object(object.clone()))
}

/// The object a `WeakReference` names, or none once it is freed.
pub(crate) fn target(reference: &Mixed) -> Option<Reference> {
    let Mixed::Object(reference) = reference else {
        return None;
    };
    let referent = reference.held_by::<Box<Referent>>(&TABLE)?;

    referent.object.borrow().as_ref().map(|object| Reference::clone(object))
}

unsafe extern "C" fn create(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the call passes `count` values and gives one holder of each.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: as above.
    let values: Vec<Mixed> = words.iter().map(|words| unsafe { words.take() }).collect();

    Words::new(reference_to(values.first().unwrap_or(&Mixed::Null)))
}

unsafe extern "C" fn construct(_: *const c_void, _: *const Words, _: usize) -> Words {
    let message = "Direct instantiation of WeakReference is not allowed, use WeakReference::create instead";
    assert!(names::raise(b"error", message), "{message}");

    Words::default()
}

unsafe extern "C" fn get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the call passes `count` values and gives one holder of each.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: as above.
    let values: Vec<Mixed> = words.iter().map(|words| unsafe { words.take() }).collect();
    let Some(Mixed::Object(reference)) = values.first() else {
        panic!("a method of WeakReference runs on its object");
    };
    let Some(referent) = reference.held_by::<Box<Referent>>(&TABLE) else {
        panic!("a method of WeakReference runs on its object");
    };
    let object = referent.object.borrow().as_ref().map(|object| Reference::clone(object));

    Words::new(object.map_or(Mixed::Null, Mixed::Object))
}
