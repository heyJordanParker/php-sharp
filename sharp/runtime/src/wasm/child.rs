//! The programs PHP's `proc_open` runs, of which a module runs none.

/// A program that runs, which no module has.
#[derive(Debug)]
pub enum Process {}

impl Process {
    /// PHP's `proc_close`.
    #[must_use]
    pub fn proc_close(self) -> i64 {
        match self {}
    }
}
