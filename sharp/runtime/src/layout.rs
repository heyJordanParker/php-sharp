//! Where each field of an object compiled code writes or reads stands. sharp/mago's native compiler tests its own
//! layout against these.

/// The offsets of the fields of one object, and its size where compiled code writes the whole of it.
pub struct Layout {
    pub name: &'static str,
    pub offsets: &'static [usize],
    /// None for an object compiled code only reads the first fields of.
    pub size: Option<usize>,
}

/// What stands beside a pointer and a length in an object compiled code reads, so each of them takes the eight bytes of
/// an `int`: nothing but where an address is narrower, as in WebAssembly. Behind a length it is always zero, since
/// compiled code reads the two as one number.
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub(crate) struct Rest([u32; (size_of::<u64>() - size_of::<usize>()) / size_of::<u32>()]);

impl Rest {
    pub(crate) const ZERO: Self = Self([0; _]);
}

pub use crate::throw::EXCEPTION;
pub use crate::throw::EXCEPTION_TEXT;
pub use crate::value::ANY;
pub use crate::value::ENTRY;
pub use crate::value::HANDLES;
pub use crate::value::HEADER;
pub use crate::value::KEYED;
pub use crate::value::LIST;
pub use crate::value::SLOT;
pub use crate::value::STRING;
pub use crate::value::TABLE;
