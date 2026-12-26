//! The rows of ext/standard's and ext/posix's smaller functions.

use std::net::Ipv4Addr;

use super::Function;
use super::Given;
use super::Refusal;
use super::array_of;
use super::at;
use super::bytes;
use super::int;
use super::or_false;
use super::written;
use crate::compiled::key_value;
use crate::console;
use crate::date;
use crate::file;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::process;
use crate::string;
use crate::value::Key;

/// `DateTimeZone::ALL` and `DateTimeZone::ALL_WITH_BC`.
const ALL_ZONES: i64 = 0x7ff;
const ALL_ZONES_WITH_BC: i64 = 0xfff;

pub(super) const STANDARD: &[(&str, Function)] = &[
    ("current(array|object $array)", |a| Ok(pointed(a, "current")?.map_or(Mixed::Bool(false), |(_, value)| value))),
    ("key(array|object $array)", |a| Ok(pointed(a, "key")?.map_or(Mixed::Null, |(key, _)| key_value(&key)))),
    ("array_first(array $array)", |a| Ok(array_of(at(a, 0))?.first().map_or(Mixed::Null, |(_, value)| value))),
    ("array_last(array $array)", |a| Ok(array_of(at(a, 0))?.last().map_or(Mixed::Null, |(_, value)| value))),
    ("is_iterable(mixed $value)", |a| traversed(at(a, 0), "is_iterable")),
    ("is_countable(mixed $value)", |a| traversed(at(a, 0), "is_countable")),
    ("lcfirst(string $string)", |a| {
        let mut text = bytes(at(a, 0));
        if let Some(first) = text.first_mut() {
            first.make_ascii_lowercase();
        }

        Ok(written(text))
    }),
    ("stripcslashes(string $string)", |a| Ok(written(string::stripcslashes(&bytes(at(a, 0)))))),
    ("count_chars(string $string, int $mode=)", count_chars),
    ("ip2long(string $ip)", |a| {
        let address = String::from_utf8(bytes(at(a, 0))).ok().and_then(|text| text.parse::<Ipv4Addr>().ok());

        Ok(or_false(address.map(|address| Mixed::Int(i64::from(u32::from(address))))))
    }),
    ("long2ip(int $ip)", |a| {
        let address = Ipv4Addr::from(int(at(a, 0)) as u32);

        Ok(written(address.to_string().into_bytes()))
    }),
    ("php_uname(string $mode=)", |a| {
        let mode = a.first().map(bytes).unwrap_or_else(|| b"a".to_vec());
        let [mode @ (b'a' | b's' | b'n' | b'r' | b'v' | b'm')] = mode[..] else {
            let why = "php_uname(): Argument #1 ($mode) must be one of \"a\", \"m\", \"n\", \"r\", \"s\", or \"v\"";

            return Err((b"ValueError", why.to_owned()));
        };

        Ok(written(process::php_uname(mode)))
    }),
    ("posix_getpid()", |_| Ok(Mixed::Int(process::getmypid()))),
    ("posix_getppid()", |_| Ok(Mixed::Int(i64::from(std::os::unix::process::parent_id())))),
    ("posix_getuid()", |_| Ok(Mixed::Int(process::getuid()))),
    ("posix_geteuid()", |_| Ok(Mixed::Int(process::geteuid()))),
    ("posix_getgid()", |_| Ok(Mixed::Int(process::getgid()))),
    ("posix_getegid()", |_| Ok(Mixed::Int(process::getegid()))),
    ("umask(?int $mask=)", |a| {
        let mask = a.first().filter(|mask| !matches!(mask, Mixed::Null)).map(int);

        Ok(Mixed::Int(process::umask(mask)))
    }),
    ("is_executable(string $filename)", |a| Ok(Mixed::Bool(file::is_executable(&bytes(at(a, 0)))))),
    ("ob_get_level()", |_| Ok(Mixed::Int(console::ob_get_level()))),
    ("ob_end_flush()", |_| Ok(Mixed::Bool(console::ob_end_flush(&mut names::warn)))),
    ("timezone_identifiers_list(int $timezoneGroup=, ?string $countryCode=)", |a| {
        let group = a.first().map_or(ALL_ZONES, int);
        if group != ALL_ZONES && group != ALL_ZONES_WITH_BC {
            let why = "timezone_identifiers_list() of one group or country is not answered yet";

            return Err((b"Error", why.to_owned()));
        }
        let zones = date::timezone_identifiers_list(group == ALL_ZONES_WITH_BC);

        Ok(Mixed::Array(Array::list(zones.iter().map(|zone| Mixed::text(zone.as_bytes())))))
    }),
];

/// `is_iterable` and `is_countable`. No native class says yet which interfaces it has, so an object isn't answered.
fn traversed(value: &Mixed, function: &str) -> Given {
    match value {
        Mixed::Object(_) => Err((b"Error", format!("{function}() of an object is not answered yet"))),
        value => Ok(Mixed::Bool(matches!(value, Mixed::Array(_)))),
    }
}

/// PHP's `count_chars`: how often each byte is in a text, or which bytes are.
fn count_chars(a: &[Mixed]) -> Given {
    let mode = a.get(1).map_or(0, int);
    if !(0..=4).contains(&mode) {
        let why = "count_chars(): Argument #2 ($mode) must be between 0 and 4 (inclusive)";

        return Err((b"ValueError", why.to_owned()));
    }
    let mut counts = [i64::default(); 256];
    for byte in bytes(at(a, 0)) {
        counts[usize::from(byte)] += 1;
    }
    let listed = (u8::MIN..=u8::MAX).zip(counts);
    if mode >= 3 {
        let kept = listed.filter(|&(_, count)| (count != 0) == (mode == 3));

        return Ok(written(kept.map(|(byte, _)| byte).collect()));
    }
    let mut counted = Array::new();
    for (byte, count) in listed {
        if mode == 0 || (count != 0) == (mode == 1) {
            counted.insert(Key::Word(i64::from(byte)), Mixed::Int(count));
        }
    }

    Ok(Mixed::Array(counted))
}

/// The entry an array's internal pointer stands at.
fn pointed(a: &[Mixed], function: &str) -> Result<Option<(Key, Mixed)>, Refusal> {
    let Some(Mixed::Array(array)) = a.first() else {
        return Err((b"Error".as_slice(), format!("{function}() of an object is not answered yet")));
    };

    Ok(array.current())
}
