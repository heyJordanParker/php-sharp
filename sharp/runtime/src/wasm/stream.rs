//! PHP's streams, of which a module opens none.

use crate::Warn;

/// A stream, which no module has.
#[derive(Debug)]
pub enum Stream {}

/// PHP's `fopen`, which opens nothing: `None`, where it returns false.
pub fn fopen(_path: &[u8], _mode: &[u8], _warn: &mut Warn<'_>) -> Option<Stream> {
    None
}
