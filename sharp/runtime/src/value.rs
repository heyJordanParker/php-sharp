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

/// Whether two texts hold the same bytes. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_equals(left: ManuallyDrop<Text>, right: ManuallyDrop<Text>) -> bool {
    **left == **right
}

/// A `List<T>`. A function takes it for the one `T` the compiler knows, so no element is tested while it runs.
#[repr(transparent)]
#[derive(Debug)]
pub struct List<T>(Reference, PhantomData<T>);

impl<T: 'static> List<T> {
    #[must_use]
    pub fn new(elements: Vec<T>) -> Self {
        Self(Reference::new(elements), PhantomData)
    }

    /// How many hold the list.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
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
        // SAFETY: a `List<T>` refers to an object whose body is a `Vec<T>`.
        let elements: &Vec<T> = unsafe { self.0.body() };

        elements
    }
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
