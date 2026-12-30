//! What the classes of ext/intl share: ICU, the texts their methods take, and how they fail.

use crate::icu;
use crate::icu::Icu;
use crate::icu::Status;
use crate::mixed::Mixed;
use crate::names;
use crate::names::Words;

/// ICU, or PHP's `Error` for a program that links none.
pub(super) fn linked() -> Result<&'static Icu, Words> {
    icu::linked().ok_or_else(|| thrown(b"error", "This program links no ICU"))
}

pub(super) fn thrown(class: &[u8], message: &str) -> Words {
    assert!(names::raise(class, message), "{message}");

    Words::default()
}

/// What a method that fails gives: `false`, with the failure kept as intl's last error.
pub(super) fn failed(icu: &Icu, method: &str, status: Status) -> Words {
    icu::set_error(status, Some(format!("{method}(): {}", icu.error_name(status))));

    Words::new(Mixed::Bool(false))
}

/// Gives `true` for what succeeded.
pub(super) fn done(icu: &Icu, method: &str, ran: Result<(), Status>) -> Words {
    ran.map_or_else(|status| failed(icu, method, status), |()| Words::new(Mixed::Bool(true)))
}

/// The bytes of a `string` argument, or none where it is left out or `null`.
pub(super) fn string(value: Option<&Mixed>) -> Option<Vec<u8>> {
    match value? {
        Mixed::Null => None,
        Mixed::String(held) => Some(held.to_vec()),
        other => Some(crate::compiled::int(other).to_string().into_bytes()),
    }
}
