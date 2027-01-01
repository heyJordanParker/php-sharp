//! The browser's names: a program there holds no PHP class and runs no text, so nothing is called by its name.

use std::ffi::c_void;

use crate::mixed::Mixed;
use crate::value::Reference;
pub use crate::words::Visibility;
pub use crate::words::Words;

/// Runs a declared function, as natively.
pub type Call = unsafe extern "C" fn(context: *const c_void, arguments: *const Words, count: usize) -> Words;

/// An object's properties by their names, which no object has here.
pub struct Shape {
    pub class: Vec<u8>,
    pub properties: Vec<Property>,
}

pub struct Property {
    pub name: Vec<u8>,
    pub visibility: Visibility,
    pub declared_by: Vec<u8>,
    pub value: Mixed,
}

#[must_use]
pub fn shape(_: &Reference) -> Option<Shape> {
    None
}

#[must_use]
pub fn reaches(visibility: Visibility, _: &[u8], _: &[u8]) -> bool {
    visibility == Visibility::Public
}

pub fn warn(_: &str) {}

#[must_use]
pub fn is_a(_: &Mixed, _: &[u8]) -> bool {
    false
}

#[must_use]
pub fn class_of(_: &Mixed, _: &[u8]) -> Vec<u8> {
    Vec::new()
}

pub(crate) fn invoke_method(_: &[u8], _: Vec<Mixed>, _: &[u8]) -> Mixed {
    Mixed::Null
}

#[must_use]
pub fn type_name(value: &Mixed) -> String {
    String::from_utf8_lossy(value.gettype()).into_owned()
}

#[must_use]
pub fn has_method(_: &[u8], _: &[u8]) -> bool {
    false
}

#[must_use]
pub fn instance_of(_: &Mixed, _: &Mixed) -> Option<bool> {
    Some(false)
}

#[must_use]
pub fn is_of_another(_: &Mixed, _: &[u8]) -> bool {
    false
}

#[must_use]
pub fn thrown_by_sharp(_: &Mixed) -> bool {
    false
}

pub const NO_CLASS_NAME: &str = "Class name must be a valid object or a string";

pub(crate) fn property_value(_: &Reference, _: &[u8]) -> Option<Mixed> {
    None
}

pub(crate) fn write_field_by(_: &Reference, _: &[u8], _: Mixed, _: &[u8], _: bool) -> Option<Mixed> {
    None
}

pub(crate) fn set_field(_: &Reference, _: &[u8], _: Mixed) -> Option<Mixed> {
    None
}

pub(crate) fn property_declared(_: &[u8], _: Option<&Reference>, _: &[u8]) -> Option<Property> {
    None
}

pub fn raise(_: &[u8], message: &str) -> bool {
    crate::console::end(message)
}
