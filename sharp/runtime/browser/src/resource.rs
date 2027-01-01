//! A value of JavaScript's that a page holds, by its number in the browser's table of them. It stands where
//! sharp/runtime has PHP's resources, which a page has none of.

use crate::value::Body;
use crate::value::Reference;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    safe fn release(number: u32);
}

/// The holder of a number, which gives it up as it goes.
struct Held(u32);

impl Body for Held {}

impl Drop for Held {
    fn drop(&mut self) {
        release(self.0);
    }
}

#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Resource(Reference);

impl Resource {
    /// The one holder of the number.
    pub fn new(number: u32) -> Self {
        Self(Reference::new(Held(number)))
    }

    /// Its number in the browser's table.
    pub fn number(&self) -> u32 {
        // SAFETY: a `Resource` refers to an object whose body is `Held`.
        unsafe { self.0.body::<Held>() }.0
    }

    pub fn id(&self) -> i64 {
        self.number().into()
    }

    pub fn text(&self) -> Vec<u8> {
        Vec::new()
    }

    pub fn is_open(&self) -> bool {
        true
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0.object() == other.0.object()
    }
}
