//! PHP's reference: one value that every holder of the object reads and writes.

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use crate::compiled;
use crate::cycles::Each;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::mixed::can_cycle;
use crate::names::Words;
use crate::value;
use crate::value::Body;
use crate::value::Header;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Tables;

/// One holder of a shared value. Compiled code holds it as it holds any counted object.
#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Shared(Reference);

/// What follows the header: the value's word, then what the word is, and the property of an object it stands for where
/// it is a reference to one, which holds no value of its own.
#[repr(C)]
struct Held(Cell<Slot>, Option<(Reference, Vec<u8>, Vec<u8>)>);

impl Body for Held {
    const TABLES: Option<&'static Tables> = Some(&SHARED);
}

pub(crate) static SHARED: Tables = Tables::of::<Held>(visit_held);

/// Visits the array or object the shared value holds.
unsafe extern "C" fn visit_held(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only a `Shared` has this visit in its table, and only the collector reads it now.
    let held = unsafe { value::body_of::<Held>(object) };
    let slot = held.0.get_mut();
    if can_cycle(&borrowed(slot)) {
        // SAFETY: the first word of an array's or object's slot is its object.
        unsafe { each(slot.as_mut_ptr().cast::<*mut Header>(), context) };
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(ManuallyDrop::into_inner(borrowed(self.0.get_mut())));
    }
}

impl Shared {
    #[must_use]
    pub fn new(value: Mixed) -> Self {
        let cyclic = can_cycle(&value);
        let shared = Self(Reference::new(Held(Cell::new(value.into_slot()), None)));
        shared.colour(cyclic);

        shared
    }

    /// A reference to the property of the name of an object, which reads and writes the property as it is.
    #[must_use]
    pub fn of_property(object: Reference, name: Vec<u8>, declared_by: Vec<u8>) -> Self {
        let held = Held(Cell::new(Mixed::Null.into_slot()), Some((object, name, declared_by)));

        Self(Reference::new(held))
    }

    /// The value, as another holder of it.
    #[must_use]
    pub fn get(&self) -> Mixed {
        if let Some((object, name, _)) = self.property() {
            return crate::names::property_value(object, name).unwrap_or(Mixed::Null);
        }

        Mixed::of_slot(&self.held().get())
    }

    pub fn set(&self, value: Mixed) {
        if let Some((object, name, declared_by)) = self.property() {
            if let Some(value) =
                crate::names::write_field_by(object, name, value, declared_by, crate::names::Write::Reference)
            {
                drop(crate::names::set_field(object, name, value));
            }

            return;
        }
        self.colour(can_cycle(&value));
        let old = self.held().replace(value.into_slot());
        // The new value stands in its place before the old one goes, whose destructor may read this one.
        drop(ManuallyDrop::into_inner(borrowed(&old)));
    }

    /// The holder as the value a register of the interpreter keeps.
    #[must_use]
    pub fn into_value(self) -> Mixed {
        Mixed::Object(self.0)
    }

    /// The shared value a register keeps, or none where it holds another value.
    #[must_use]
    pub fn of_value(value: &Mixed) -> Option<Self> {
        match value {
            Mixed::Object(held) if held.has(&SHARED) => Some(Self(held.clone())),
            _ => None,
        }
    }

    /// A shared value that holds an array or an object can be in a cycle from then on.
    fn colour(&self, cyclic: bool) {
        if cyclic {
            self.0.colour_as(&SHARED);
        }
    }

    /// The words of the value, with no holder of their own.
    pub(crate) fn words(&self) -> Slot {
        self.held().get()
    }

    fn held(&self) -> &Cell<Slot> {
        // SAFETY: only `new` makes a `Shared`, whose body is a `Held`.
        &unsafe { self.0.body::<Held>() }.0
    }

    /// The object, the name and the declaring class of the property this is a reference to.
    fn property(&self) -> Option<(&Reference, &[u8], &[u8])> {
        // SAFETY: only `new` makes a `Shared`, whose body is a `Held`.
        let held = unsafe { self.0.body::<Held>() }.1.as_ref();

        held.map(|(object, name, declared_by)| (object, name.as_slice(), declared_by.as_slice()))
    }
}

/// A new shared value, which holds the value once more.
///
/// # Safety
///
/// `value` points at the words of a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_new(value: *const Words) -> Shared {
    // SAFETY: the caller's contract above.
    Shared::new(unsafe { read(value) })
}

/// The shared value a parameter by reference takes: the one a call passes, or a new one that holds the value a call
/// passes by value, as the value of any type.
///
/// # Safety
///
/// `value` points at the words of a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_of(value: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let value = unsafe { read(value) };
    let shared = Shared::of_value(&value).unwrap_or_else(|| Shared::new(value));

    Words::new(shared.into_value())
}

/// A reference to the property of the name of an object, which `&$object->name` makes where compiled code knows no field.
///
/// # Safety
///
/// `object` points at the words of a value, and `name` is a property's name.
///
/// # Panics
///
/// Panics where the value is no object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_share(object: *const Words, name: ManuallyDrop<value::Text>) -> Shared {
    // SAFETY: the caller's contract above.
    let held = unsafe { read(object) };

    of_property(&held, &name).unwrap_or_else(|| {
        panic!("Attempt to assign property \"{}\" on a value that is no object", String::from_utf8_lossy(&name))
    })
}

/// The shared value that is the object's property, or none for a value that is no object.
#[must_use]
pub fn of_property(object: &Mixed, name: &[u8]) -> Option<Shared> {
    let Mixed::Object(object) = object else {
        return None;
    };
    let class = crate::names::class_of(&Mixed::Object(object.clone()), b"");
    let declared_by =
        crate::names::property_declared(&class, Some(object), name).map_or(class, |declared| declared.declared_by);

    Some(Shared::of_property(object.clone(), name.to_vec(), declared_by))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_shared_get(shared: ManuallyDrop<Shared>) -> Words {
    Words::new(shared.get())
}

/// Writes the shared value, which holds the new value once more.
///
/// # Safety
///
/// `value` points at the words of a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_set(shared: ManuallyDrop<Shared>, value: *const Words) -> bool {
    // SAFETY: the caller's contract above.
    shared.set(unsafe { read(value) });

    true
}

/// `&$array[$key]` on a local or property that holds an array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_share(array: &mut Array, word: u64, tag: u64) -> Shared {
    array.share(&compiled::key(&borrowed(&[word, tag])))
}

/// `&$array[]` on a local or property that holds an array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_share_next(array: &mut Array) -> Shared {
    array.share_next()
}

/// `&$array[]` on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_share_next(slot: &mut Slot) -> Shared {
    within(slot, Array::share_next)
}

/// What passing `...$array` by reference does: each entry comes to hold a shared value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_share_all(array: &mut Array) {
    let mut position = 0;
    while let Some((next, key, _)) = array.entry_from(position) {
        drop(array.share(&key));
        position = next;
    }
}

/// [`sharp_array_share_all`] on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_share_all(slot: &mut Slot) {
    within(slot, |array| sharp_array_share_all(array));
}

/// Adds each entry of an array whose entries hold shared values to the arguments a variadic parameter by reference
/// takes: a string key stays, and an integer one takes the next place.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_bind_all(array: &mut Array, word: u64, tag: u64) {
    let Mixed::Array(mut spread) = (*borrowed(&[word, tag])).clone() else {
        return;
    };
    let mut position = 0;
    while let Some((next, key, _)) = spread.entry_from(position) {
        let shared = spread.share(&key);
        let key = if matches!(key, Key::Text(_)) { key } else { Key::Word(array.len() as i64) };
        array.bind(key, shared);
        position = next;
    }
}

/// `&$array[$key]` on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_share(slot: &mut Slot, word: u64, tag: u64) -> Shared {
    within(slot, |array| sharp_array_share(array, word, tag))
}

/// What a turn of `foreach ($value as $key => &$part)` binds, where the value is an array or an object.
///
/// # Panics
///
/// Panics for an object whose class declares its properties, and for a value of any other type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_walked_share(slot: &mut Slot, word: u64, tag: u64) -> Shared {
    if let Mixed::Object(object) = &*borrowed(slot) {
        let mut shared = None;
        object.edit_properties(|properties| shared = Some(sharp_array_share(properties, word, tag)));

        return shared
            .unwrap_or_else(|| panic!("A loop by reference over an object of this class is not compiled yet"));
    }

    within(slot, |array| sharp_array_share(array, word, tag))
}

/// `$array[$key] = &$value` on a local or property that holds an array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_bind(array: &mut Array, word: u64, tag: u64, shared: ManuallyDrop<Shared>) {
    array.bind(compiled::key(&borrowed(&[word, tag])), Shared::clone(&shared));
}

/// `$array[$key] = &$value` on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_bind(slot: &mut Slot, word: u64, tag: u64, shared: ManuallyDrop<Shared>) {
    within(slot, |array| sharp_array_bind(array, word, tag, shared));
}

/// `$array[] = &$value` on a local or property that holds an array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_bind_next(array: &mut Array, shared: ManuallyDrop<Shared>) {
    array.bind_next(Shared::clone(&shared));
}

/// `$array[] = &$value` on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_bind_next(slot: &mut Slot, shared: ManuallyDrop<Shared>) {
    within(slot, |array| sharp_array_bind_next(array, shared));
}

/// Runs `write` on the array the slot holds, which null becomes first, as PHP's write does.
///
/// # Panics
///
/// Panics for any other value, as PHP's `Error` does.
fn within<T>(slot: &mut Slot, write: impl FnOnce(&mut Array) -> T) -> T {
    let mut array = match ManuallyDrop::into_inner(borrowed(slot)) {
        Mixed::Null => Array::new(),
        Mixed::Array(array) => array,
        _ => panic!("Cannot use a scalar value as an array"),
    };
    let written = write(&mut array);
    *slot = Mixed::Array(array).into_slot();

    written
}

/// The value the words hold, as another holder of it.
///
/// # Safety
///
/// `value` points at the words of a value.
pub(crate) unsafe fn read(value: *const Words) -> Mixed {
    // SAFETY: the caller's contract above, and a slot is laid out as the words are.
    Mixed::of_slot(unsafe { &*value.cast::<Slot>() })
}
