//! The functions of PHP's that no module answers, since it has no system beneath it that does.

use super::Function;
use super::Writer;

pub(super) const CONTEXTS: &[(&str, Function)] = &[];
pub(super) const CURL: &[(&str, Function)] = &[];
pub(super) const INTL: &[(&str, Function)] = &[];
pub(super) const OPENSSL: &[(&str, Function)] = &[];
pub(super) const SIGNALS: &[(&str, Function)] = &[];
pub(super) const SYSTEM: &[(&str, Function)] = &[];
pub(super) const WRITERS: &[(&str, Writer)] = &[];
