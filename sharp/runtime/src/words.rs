//! What compiled code and the runtime pass each other as plain words, the same size on every processor.

use std::ffi::c_void;

use crate::mixed::Mixed;

/// A count or a place as compiled code holds it, an `int`. In the browser an address has 32 bits, so there it is wider
/// than a `usize`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Size(u64);

impl Size {
    #[must_use]
    #[inline]
    pub const fn of(size: usize) -> Self {
        Self(size as u64)
    }

    #[must_use]
    #[inline]
    #[expect(clippy::cast_possible_truncation, reason = "compiled code counts only what memory holds")]
    pub const fn get(self) -> usize {
        self.0 as usize
    }
}

/// A value of any type as a slot holds it, with its holder.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Words {
    pub(crate) word: u64,
    pub(crate) tag: u64,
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

    /// The words a place of a property holds, as they lie there.
    pub(crate) fn from_slot([word, tag]: [u64; 2]) -> Self {
        Self { word, tag }
    }

    pub(crate) fn into_slot(self) -> [u64; 2] {
        [self.word, self.tag]
    }

    /// Whether these are not [`Words::unwritten`].
    pub(crate) fn is_written(&self) -> bool {
        self.word != 1 || self.tag != Self::unwritten().tag
    }

    /// The words of the object `header` starts.
    pub(crate) fn object(header: *const c_void) -> Self {
        Self { word: header as u64, tag: crate::mixed::OBJECT }
    }

    /// The value, held once more, whose holder stays theirs.
    #[must_use]
    pub fn value(&self) -> Mixed {
        (*self.lent()).clone()
    }

    /// The value these words hold, whose holder stays theirs.
    pub(crate) fn lent(&self) -> std::mem::ManuallyDrop<Mixed> {
        crate::mixed::borrowed(&[self.word, self.tag])
    }

    /// The value, with the holder these words had.
    ///
    /// # Safety
    ///
    /// `Words::new` made these words, or compiled code that holds a value of any type the same way, and nothing took
    /// their holder before.
    #[must_use]
    pub unsafe fn take(self) -> Mixed {
        let slot = [self.word, self.tag];
        let value = crate::mixed::borrowed(&slot);

        std::mem::ManuallyDrop::into_inner(value)
    }
}

/// Who may read a property.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Protected,
    Private,
}
