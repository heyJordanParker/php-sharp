//! The values compiled code and a Rust function pass each other.
//!
//! Each is one pointer to a counted object that starts with the header compiled code writes, so a call copies no text and
//! no list, and counts its holders as compiled code does. A function takes each as a holder of its own, and gives one back.

use std::cell::Cell;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::ops::Range;
use std::ptr::NonNull;

/// The start of every object, as compiled code lays it out.
#[repr(C)]
struct Header {
    holders: Cell<i64>,
    table: &'static Table,
}

/// The first entry of an object's table, which frees it. A class's methods follow.
#[repr(C)]
struct Table {
    free: unsafe extern "C" fn(NonNull<Header>),
}

/// An object Rust makes: the header, then what it holds.
#[repr(C)]
struct Object<T> {
    header: Header,
    body: T,
}

impl<T: 'static> Object<T> {
    const TABLE: &'static Table = &Table { free: Self::free };

    unsafe extern "C" fn free(object: NonNull<Header>) {
        // SAFETY: only `Reference::new` gives an object this table, and its last holder is gone.
        drop(unsafe { Box::from_raw(object.cast::<Self>().as_ptr()) });
    }
}

/// One holder of a counted object.
#[repr(transparent)]
#[derive(Debug)]
pub struct Reference(NonNull<Header>);

impl Reference {
    fn new<T>(body: T) -> Self
    where
        T: 'static,
    {
        let header = Header { holders: Cell::new(1), table: Object::<T>::TABLE };

        Self(NonNull::from(Box::leak(Box::new(Object { header, body }))).cast())
    }

    /// How many hold the object.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.header().holders.get()
    }

    fn header(&self) -> &Header {
        // SAFETY: the object lives while it has a holder, as `self` is.
        unsafe { self.0.as_ref() }
    }

    /// What follows the header.
    ///
    /// # Safety
    ///
    /// The object starts its body with a `T`.
    unsafe fn body<T>(&self) -> &T {
        // SAFETY: the caller's contract above, and the object lives while `self` holds it.
        unsafe { &self.0.cast::<Object<T>>().as_ref().body }
    }
}

impl Clone for Reference {
    fn clone(&self) -> Self {
        self.header().holders.set(self.holders() + 1);

        Self(self.0)
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        let holders = self.holders() - 1;
        self.header().holders.set(holders);
        if holders == 0 {
            // SAFETY: the object's own table frees it, and no holder is left to read it.
            unsafe { (self.header().table.free)(self.0) };
        }
    }
}

/// A `string`: bytes in a buffer of its own, or a view into another's.
#[repr(transparent)]
#[derive(Clone, Debug)]
pub struct Text(Reference);

/// What a `string` object holds. Compiled code writes a literal as one that no holder ever frees.
#[repr(C)]
struct Bytes {
    start: NonNull<u8>,
    length: usize,
    /// The text whose buffer this one views, and none for a text that owns its buffer.
    of: Option<Text>,
}

impl Drop for Bytes {
    fn drop(&mut self) {
        if self.of.is_none() {
            let buffer = NonNull::slice_from_raw_parts(self.start, self.length);
            // SAFETY: `Text::new` leaked this box, and each view of it holds this object, so none is left.
            drop(unsafe { Box::from_raw(buffer.as_ptr()) });
        }
    }
}

impl Text {
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        let buffer = Box::leak(bytes.into_boxed_slice());
        let length = buffer.len();

        Self(Reference::new(Bytes { start: NonNull::from(buffer).cast(), length, of: None }))
    }

    /// The bytes of `range`, which share this text's buffer.
    ///
    /// # Panics
    ///
    /// When `range` is not inside the text.
    #[must_use]
    pub fn view(&self, range: Range<usize>) -> Self {
        let part = &self[range];
        let of = self.bytes().of.clone().unwrap_or_else(|| self.clone());

        Self(Reference::new(Bytes { start: NonNull::from(part).cast(), length: part.len(), of: Some(of) }))
    }

    /// How many hold the text.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
    }

    fn bytes(&self) -> &Bytes {
        // SAFETY: a `Text` refers to an object whose body is `Bytes`.
        unsafe { self.0.body() }
    }
}

impl Deref for Text {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        let bytes = self.bytes();
        // SAFETY: `start` points at `length` bytes of the buffer the object, or the one it views, keeps unchanged.
        unsafe { std::slice::from_raw_parts(bytes.start.as_ptr(), bytes.length) }
    }
}

/// The `string` that holds each of `count` texts at `parts` one after another.
///
/// # Safety
///
/// `parts` points at `count` texts, which stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_join(parts: *const Text, count: usize) -> Text {
    // SAFETY: the caller's contract above.
    let parts = unsafe { std::slice::from_raw_parts(parts, count) };
    let mut joined = Vec::with_capacity(parts.iter().map(|part| part.len()).sum());
    for part in parts {
        joined.extend_from_slice(part);
    }

    Text::new(joined)
}

/// `value` in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_int(value: i64) -> Text {
    Text::new(value.to_string().into_bytes())
}

/// Whether two `string?`s are both null or hold the same bytes. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_equals(left: ManuallyDrop<Option<Text>>, right: ManuallyDrop<Option<Text>>) -> bool {
    left.as_deref() == right.as_deref()
}

/// What a `List` object holds, the parts of a `Vec`, which compiled code reads its elements and its length from.
#[repr(C)]
struct Elements<T> {
    start: NonNull<T>,
    length: usize,
    capacity: usize,
}

impl<T> Elements<T> {
    fn new(elements: Vec<T>) -> Self {
        let mut elements = ManuallyDrop::new(elements);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(elements.as_mut_ptr()) };

        Self { start, length: elements.len(), capacity: elements.capacity() }
    }
}

impl<T> Drop for Elements<T> {
    fn drop(&mut self) {
        // SAFETY: the parts are those `new` took from a `Vec`, or that a push left in one.
        drop(unsafe { Vec::from_raw_parts(self.start.as_ptr(), self.length, self.capacity) });
    }
}

/// A `List<T>`. A function takes it for the one `T` the compiler knows, so no element is tested while it runs.
#[repr(transparent)]
#[derive(Debug)]
pub struct List<T>(Reference, PhantomData<T>);

impl<T: 'static> List<T> {
    #[must_use]
    pub fn new(elements: Vec<T>) -> Self {
        Self(Reference::new(Elements::new(elements)), PhantomData)
    }

    /// How many hold the list.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
    }

    /// Replaces the element at `index`, in a copy when the list has other holders.
    ///
    /// # Panics
    ///
    /// When the list has no element at `index`.
    pub fn set(&mut self, index: usize, element: T)
    where
        T: Clone,
    {
        let elements = self.own();
        // SAFETY: `start` points at `length` elements, which this holder alone reads.
        let held = unsafe { std::slice::from_raw_parts_mut(elements.start.as_ptr(), elements.length) };
        held[index] = element;
    }

    /// What the object holds, once no other holder reads it: a list with other holders becomes a copy first.
    fn own(&mut self) -> &mut Elements<T>
    where
        T: Clone,
    {
        if self.holders() > 1 {
            *self = Self::new(self.to_vec());
        }
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`, which no other holder reads.
        unsafe { &mut self.0.0.cast::<Object<Elements<T>>>().as_mut().body }
    }

    /// Adds `element` at the end. A list with other holders becomes a copy first, which they don't see change.
    pub fn add(&mut self, element: T)
    where
        T: Clone,
    {
        let elements = self.own();
        // SAFETY: the parts are a `Vec`'s, and go back into the object once it holds the element.
        let mut held = unsafe { Vec::from_raw_parts(elements.start.as_ptr(), elements.length, elements.capacity) };
        held.push(element);
        std::mem::forget(std::mem::replace(elements, Elements::new(held)));
    }
}

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

impl<T: 'static> Deref for List<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`.
        let elements: &Elements<T> = unsafe { self.0.body() };

        // SAFETY: `start` points at `length` elements, which change only while one holder writes them.
        unsafe { std::slice::from_raw_parts(elements.start.as_ptr(), elements.length) }
    }
}

/// The `List` of the `count` values at `values`, each an `int` or the bits of a `float`.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_words(values: *const i64, count: usize) -> List<i64> {
    // SAFETY: the caller's contract above.
    List::new(unsafe { std::slice::from_raw_parts(values, count) }.to_vec())
}

/// The `List<bool>` of the `count` values at `values`.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_bytes(values: *const bool, count: usize) -> List<bool> {
    // SAFETY: the caller's contract above.
    List::new(unsafe { std::slice::from_raw_parts(values, count) }.to_vec())
}

/// The `List` of the `count` objects at `values`, whose holder it becomes.
///
/// # Safety
///
/// `values` points at `count` references, which the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_references(values: *const Reference, count: usize) -> List<Reference> {
    // SAFETY: the caller's contract above.
    let values = unsafe { std::slice::from_raw_parts(values.cast::<ManuallyDrop<Reference>>(), count) };
    // SAFETY: the caller gives each reference up, so the list alone drops it.
    List::new(values.iter().map(|value| ManuallyDrop::into_inner(unsafe { std::ptr::read(value) })).collect())
}

/// Adds an `int`, or the bits of a `float`, to the list the slot holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_add_word(list: &mut List<i64>, value: i64) {
    list.add(value);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_add_byte(list: &mut List<bool>, value: bool) {
    list.add(value);
}

/// Adds an object to the list the slot holds, which becomes its holder.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_add_reference(list: &mut List<Reference>, value: Reference) {
    list.add(value);
}

/// Replaces the `int`, or the bits of a `float`, at an index the list the slot holds has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_set_word(list: &mut List<i64>, index: usize, value: i64) {
    list.set(index, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_set_byte(list: &mut List<bool>, index: usize, value: bool) {
    list.set(index, value);
}

/// Replaces an object at an index the list the slot holds has, which becomes the holder of the new one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_set_reference(list: &mut List<Reference>, index: usize, value: Reference) {
    list.set(index, value);
}

/// The message of a read or a write of a `List` at an index it does not have.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_undefined_key(index: i64) -> Text {
    Text::new(format!("Undefined array key {index}").into_bytes())
}

/// The function a closure runs, which takes the closure, as a method takes its object, then the argument.
pub type Code<A, R> = unsafe extern "C" fn(Reference, A) -> R;

/// A closure from an `A` to an `R`: an object that holds its function, then what the function captured.
#[repr(transparent)]
#[derive(Debug)]
pub struct Closure<A, R>(Reference, PhantomData<Code<A, R>>);

#[repr(C)]
struct Captured<A, R, C> {
    code: Code<A, R>,
    captured: C,
}

impl<A: 'static, R: 'static> Closure<A, R> {
    #[must_use]
    pub fn new<C>(code: Code<A, R>, captured: C) -> Self
    where
        C: 'static,
    {
        Self(Reference::new(Captured { code, captured }), PhantomData)
    }

    /// Calls the closure's function, with no other code between.
    pub fn call(&self, argument: A) -> R {
        // SAFETY: the body of a closure's object starts with its `Code<A, R>`.
        let code: &Code<A, R> = unsafe { self.0.body() };

        // SAFETY: the function takes this closure, which it releases, and an argument of its own type.
        unsafe { code(self.0.clone(), argument) }
    }

    /// What the closure `closure` captured.
    ///
    /// # Safety
    ///
    /// `closure` is a `Closure<A, R>` that `new` made with a `C`.
    #[must_use]
    pub unsafe fn captured<C>(closure: &Reference) -> &C {
        // SAFETY: the caller's contract above.
        let body: &Captured<A, R, C> = unsafe { closure.body() };

        &body.captured
    }
}

impl<A, R> Clone for Closure<A, R> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}
