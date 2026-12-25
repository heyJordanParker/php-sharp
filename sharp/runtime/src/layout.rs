//! Where each field of an object compiled code writes or reads stands. sharp/mago's native compiler tests its own
//! layout against these.

/// The offsets of the fields of one object, and its size where compiled code writes the whole of it.
pub struct Layout {
    pub name: &'static str,
    pub offsets: &'static [usize],
    /// None for an object compiled code only reads the first fields of.
    pub size: Option<usize>,
}

pub use crate::mixed::ARRAY_OBJECT;
pub use crate::throw::EXCEPTION;
pub use crate::throw::EXCEPTION_TEXT;
pub use crate::value::DYNAMIC_OBJECT;
pub use crate::value::ENTRY;
pub use crate::value::HANDLES;
pub use crate::value::HEADER;
pub use crate::value::KEYED;
pub use crate::value::LIST;
pub use crate::value::SLOT;
pub use crate::value::STRING;
pub use crate::value::TABLE;
