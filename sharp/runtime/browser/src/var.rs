//! The shape of a PHP object, which a page has none of.

use crate::mixed::Mixed;
use crate::names::Visibility;
use crate::value::Reference;

pub(crate) struct Property {
    pub name: Vec<u8>,
    pub visibility: Visibility,
    pub value: Mixed,
}

pub(crate) struct Shape {
    pub properties: Vec<Property>,
}

pub(crate) fn shape(_: &Reference) -> Option<Shape> {
    None
}

pub fn unserialize(_: &[u8], _: &mut dyn FnMut(&str)) -> Result<Mixed, ()> {
    Err(())
}
