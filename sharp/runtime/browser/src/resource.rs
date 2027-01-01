//! PHP's resources, which a page has none of.

use crate::value::Reference;

#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Resource(Reference);

impl Resource {
    pub fn id(&self) -> i64 {
        i64::from(self.0.number())
    }

    pub fn text(&self) -> Vec<u8> {
        Vec::new()
    }

    pub fn is_open(&self) -> bool {
        false
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0.object() == other.0.object()
    }
}
