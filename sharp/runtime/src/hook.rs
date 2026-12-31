//! A call of a part of the runtime that only some programs reach, such as the functions PHP runs as a program ends.
//! What every program runs calls the part through a hook, which the part sets as a program first reaches it. So a
//! program that never does links none of it.

use std::sync::OnceLock;

pub(crate) struct Hook<Part>(OnceLock<Part>);

impl<Part: Copy> Hook<Part> {
    pub(crate) const fn new() -> Self {
        Self(OnceLock::new())
    }

    /// Has the runtime call `part` from now on.
    pub(crate) fn set(&self, part: Part) {
        let _ = self.0.set(part);
    }

    /// What the program reached, if it did.
    pub(crate) fn get(&self) -> Option<Part> {
        self.0.get().copied()
    }
}
