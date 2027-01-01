//! The rows of ext/date's functions.

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::int;
use super::written;
use crate::classes::locale;
use crate::clock;
use crate::console;
use crate::date;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::value::Key;
use crate::value::Text;

/// The letters `idate` answers.
const NUMBERED: &[u8] = b"djNwzWmntLyYoBghHGisIZU";

pub(super) const DATES: &[(&str, Function)] = &[
    ("date_parse(string $datetime)", |a| Ok(Mixed::Array(date::parse(None, &bytes(at(a, 0)))))),
    ("date_parse_from_format(string $format, path $datetime)", |a| {
        Ok(Mixed::Array(date::parse(Some(&bytes(at(a, 0))), &bytes(at(a, 1)))))
    }),
    ("flush()", |_| {
        console::flush();

        Ok(Mixed::Null)
    }),
    ("date(string $format, ?int $timestamp=)", |a| Ok(written(date::date(&bytes(at(a, 0)), timestamp(a, 1))))),
    ("idate(string $format, ?int $timestamp=)", idate),
    ("getdate(?int $timestamp=)", getdate),
    ("checkdate(int $month, int $day, int $year)", |a| {
        Ok(Mixed::Bool(date::checkdate(int(at(a, 0)), int(at(a, 1)), int(at(a, 2)))))
    }),
    ("strtotime(string $datetime, ?int $baseTimestamp=)", |a| {
        Ok(match date::strtotime(&bytes(at(a, 0)), timestamp(a, 1)) {
            Ok(found) => found.map_or(Mixed::Bool(false), Mixed::Int),
            Err(date::TooFar) => too_far("strtotime"),
        })
    }),
    ("mktime(int $hour, ?int $minute=, ?int $second=, ?int $month=, ?int $day=, ?int $year=)", |a| {
        Ok(date::mktime(fields(a), false).map_or_else(|| too_far("mktime"), Mixed::Int))
    }),
    ("gmmktime(int $hour, ?int $minute=, ?int $second=, ?int $month=, ?int $day=, ?int $year=)", |a| {
        Ok(date::mktime(fields(a), true).map_or_else(|| too_far("gmmktime"), Mixed::Int))
    }),
    ("date_default_timezone_get()", |_| Ok(Mixed::String(date::default_zone()))),
    // ext/intl's, which asks ICU nothing, so every program has it.
    ("locale_get_default()", |_| Ok(Mixed::String(Text::new(locale::default_locale())))),
    ("timezone_name_from_abbr(string $abbr, int $utcOffset=, int $isDST=)", |a| {
        let (offset, summer) = (super::given(a, 1).map_or(-1, int), super::given(a, 2).map_or(-1, int));
        let zone = date::timezone_name_from_abbr(&bytes(at(a, 0)), offset, summer);

        Ok(zone.map_or(Mixed::Bool(false), Mixed::text))
    }),
    ("timezone_abbreviations_list()", |_| Ok(Mixed::Array(date::timezone_abbreviations_list()))),
    ("date_default_timezone_set(string $timezoneId)", |a| {
        let zone = bytes(at(a, 0));
        let set = date::set_default_zone(&zone);
        if !set {
            let zone = String::from_utf8_lossy(&zone);
            names::raise_error(
                crate::handlers::E_NOTICE,
                &format!("date_default_timezone_set(): Timezone ID '{zone}' is invalid"),
            );
        }

        Ok(Mixed::Bool(set))
    }),
];

/// The argument at `place`, or the time now where it is absent or null.
fn timestamp(a: &[Mixed], place: usize) -> i64 {
    a.get(place).filter(|given| !matches!(given, Mixed::Null)).map_or_else(clock::time, int)
}

fn fields(a: &[Mixed]) -> [Option<i64>; 6] {
    std::array::from_fn(|place| a.get(place).filter(|given| !matches!(given, Mixed::Null)).map(int))
}

fn too_far(function: &str) -> Mixed {
    names::warn(&format!("{function}(): Epoch doesn't fit in a PHP integer"));

    Mixed::Bool(false)
}

fn idate(a: &[Mixed]) -> Given {
    let format = bytes(at(a, 0));
    if format.len() != 1 {
        names::warn("idate(): idate format is one char");

        return Ok(Mixed::Bool(false));
    }
    let answered = format.iter().all(|letter| NUMBERED.contains(letter));
    let text = date::date(&format, timestamp(a, 1));
    let number = String::from_utf8(text).ok().filter(|_| answered).and_then(|text| text.parse::<i64>().ok());
    // PHP takes -1 for its own mark of a letter it doesn't know.
    let Some(number) = number.filter(|&number| number != -1) else {
        names::warn("idate(): Unrecognized date format token");

        return Ok(Mixed::Bool(false));
    };

    Ok(Mixed::Int(number))
}

fn getdate(a: &[Mixed]) -> Given {
    let timestamp = timestamp(a, 0);
    let mut told = Array::new();
    let text = |format: &[u8]| date::date(format, timestamp);
    let number =
        |format: &[u8]| Mixed::Int(String::from_utf8(text(format)).map_or(0, |text| text.parse().unwrap_or(0)));
    for (name, value) in [
        ("seconds", number(b"s")),
        ("minutes", number(b"i")),
        ("hours", number(b"G")),
        ("mday", number(b"j")),
        ("wday", number(b"w")),
        ("mon", number(b"n")),
        ("year", number(b"Y")),
        ("yday", number(b"z")),
        ("weekday", written(text(b"l"))),
        ("month", written(text(b"F"))),
    ] {
        told.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
    }
    told.insert(Key::Word(0), Mixed::Int(timestamp));

    Ok(Mixed::Array(told))
}
