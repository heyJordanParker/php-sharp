//! The calls a program is in, which a module can't read: WebAssembly gives a program no look at its own stack.

/// A function the program is in, and the line it is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub name: &'static [u8],
    pub file: &'static [u8],
    pub line: u64,
    pub instance: bool,
}

/// None, as of a program that keeps no table of its code.
#[must_use]
pub fn levels() -> Option<Vec<Option<Level>>> {
    None
}

/// Runs what an interpreter runs, whose calls no trace lists.
pub(crate) fn entered(work: &mut dyn FnMut()) {
    work();
}
