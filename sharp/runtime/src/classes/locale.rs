//! ext/intl's `Locale`, as far as a program asks which locale it runs in.

use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::mixed::Mixed;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Held;

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"Locale", table: &TABLE, make: construct, methods: &[], statics: &[(b"getDefault", get_default)] };

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));

    Words::new(Mixed::Object(Reference::built_in(&TABLE, Held)))
}

/// The `intl.default_locale` setting, or the locale ICU reads from the environment.
unsafe extern "C" fn get_default(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));

    text(&default_locale())
}

/// ext/intl's `intl_locale_get_default`.
pub(crate) fn default_locale() -> Vec<u8> {
    let set = crate::ini::ini_get(b"intl.default_locale").filter(|set| !set.is_empty());

    set.unwrap_or_else(|| of_environment(|name| std::env::var(name).ok()).into_bytes())
}

/// ICU's `uprv_getDefaultLocaleID`: the first of the variables that is set, without its codeset, and `en_US_POSIX`
/// for the locale of C.
fn of_environment(variable: impl Fn(&str) -> Option<String>) -> String {
    let set =
        ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(|name| variable(name).filter(|held| !held.is_empty()));
    let held = set.unwrap_or_default();
    let named = held.split(['.', '@']).next().unwrap_or_default();

    match named {
        "" | "C" | "POSIX" => "en_US_POSIX".to_owned(),
        named => named.to_owned(),
    }
}
