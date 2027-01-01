//! What sharp/runtime finds by its name on the server. A page's code names each thing as it compiles, so nothing is.

use std::ffi::c_void;
use std::mem::ManuallyDrop;

use crate::mixed::Mixed;
use crate::value::Reference;

/// A value of any type as a slot holds it, with its holder.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Words {
    word: u64,
    tag: u64,
}

impl Words {
    #[must_use]
    pub fn new(value: Mixed) -> Self {
        let [word, tag] = value.into_slot();

        Self { word, tag }
    }

    /// What the place of a property of any type holds until its first write: null, with a word no written null has.
    pub(crate) fn unwritten() -> Self {
        Self { word: 1, tag: Self::new(Mixed::Null).tag }
    }

    pub(crate) fn from_slot([word, tag]: [u64; 2]) -> Self {
        Self { word, tag }
    }

    pub(crate) fn into_slot(self) -> [u64; 2] {
        [self.word, self.tag]
    }

    /// The words of the object `header` starts.
    pub(crate) fn object(header: *const c_void) -> Self {
        Self { word: header.expose_provenance() as u64, tag: crate::mixed::OBJECT }
    }

    /// The value, with the holder these words had.
    ///
    /// # Safety
    ///
    /// Nothing took their holder before.
    #[must_use]
    pub unsafe fn take(self) -> Mixed {
        ManuallyDrop::into_inner(crate::mixed::borrowed(&[self.word, self.tag]))
    }

    pub(crate) fn is_written(&self) -> bool {
        self.word != 1 || self.tag != Self::unwritten().tag
    }
}

/// Who reads a property of a class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

pub fn class_of(_: &Mixed, of: &[u8]) -> Vec<u8> {
    of.to_vec()
}

pub fn is_a(_: &Mixed, _: &[u8]) -> bool {
    false
}

pub fn invoke_method(_: &[u8], _: Vec<Mixed>, _: &[u8]) -> Mixed {
    Mixed::Null
}

pub fn raise(_: &[u8], _: &str) -> bool {
    false
}

pub fn type_name(value: &Mixed) -> String {
    match value {
        Mixed::Null => "null",
        Mixed::Bool(_) => "bool",
        Mixed::Int(_) => "int",
        Mixed::Float(_) => "float",
        Mixed::String(_) => "string",
        _ => "object",
    }
    .to_owned()
}

pub const NO_CLASS_NAME: &str = "Class name must be a valid object or a string";

pub fn has_method(_: &[u8], _: &[u8]) -> bool {
    false
}

pub(crate) fn thrown_by_sharp(_: &Mixed) -> bool {
    false
}

pub fn instance_of(_: &Mixed, _: &Mixed) -> Option<bool> {
    Some(false)
}

pub fn is_of_another(_: &Mixed, _: &[u8]) -> bool {
    false
}

pub fn reaches(_: Visibility, _: &[u8], _: &[u8]) -> bool {
    false
}

pub fn warn(_: &str) {}

/// The properties of an object that says them by name, as none of a page's does.
pub struct Shape {
    pub properties: Vec<Property>,
}

pub struct Property {
    pub name: Vec<u8>,
    pub declared_by: Vec<u8>,
    pub visibility: Visibility,
    pub value: Mixed,
}

pub fn shape(_: &Reference) -> Option<Shape> {
    None
}

pub(crate) fn fatal(_: &str, _: &Mixed) -> Option<String> {
    None
}
