//! ext/date's `gmdate` and `timezone_identifiers_list`, over the timezone database PHP compiles in.

use std::io::Write as _;

include!(concat!(env!("OUT_DIR"), "/timezones.rs"));

/// PHP's `timezone_identifiers_list`, of `DateTimeZone::ALL`, or of `ALL_WITH_BC` with `old_names`.
#[must_use]
pub fn timezone_identifiers_list(old_names: bool) -> &'static [&'static str] {
    if old_names { &ALL_WITH_BC } else { &ALL }
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A UTC time as its calendar parts.
struct Parts {
    timestamp: i64,
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    /// From 0, Sunday.
    weekday: u32,
    /// From 0.
    yearday: u32,
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn parts(timestamp: i64) -> Parts {
    let days = timestamp.div_euclid(86_400);
    let time = timestamp.rem_euclid(86_400) as u32;
    // The civil calendar from days, counted from 0000-03-01 in eras of 400 years.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_march_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * of_march_year + 2) / 153;
    let day = (of_march_year - (153 * march_month + 2) / 5 + 1) as u32;
    let month = (if march_month < 10 { march_month + 3 } else { march_month - 9 }) as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let before = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let yearday = before[month as usize - 1] + day - 1 + u32::from(month > 2 && is_leap(year));

    Parts {
        timestamp,
        year,
        month,
        day,
        hour: time / 3600,
        minute: time / 60 % 60,
        second: time % 60,
        weekday: (days + 4).rem_euclid(7) as u32,
        yearday,
    }
}

/// The ISO 8601 week of the year, and the year it belongs to.
fn iso_week(parts: &Parts) -> (u32, i64) {
    let weekday = (parts.weekday + 6) % 7;
    let week = (parts.yearday + 10 - weekday) / 7;
    let weeks = |year: i64| {
        // A year has 53 weeks when it starts on a Thursday, or on a Wednesday in a leap year.
        let last = |year: i64| (year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400)).rem_euclid(7);
        if last(year) == 4 || last(year - 1) == 3 { 53 } else { 52 }
    };
    if week == 0 {
        (weeks(parts.year - 1), parts.year - 1)
    } else if week > weeks(parts.year) {
        (1, parts.year + 1)
    } else {
        (week, parts.year)
    }
}

/// PHP's `gmdate`: `format` with each of its letters filled in from `timestamp` in UTC.
#[must_use]
pub fn gmdate(format: &[u8], timestamp: i64) -> Vec<u8> {
    let parts = parts(timestamp);
    let mut out = Vec::with_capacity(format.len() * 4);
    let mut letters = format.iter();
    while let Some(&letter) = letters.next() {
        if letter == b'\\' {
            out.extend(letters.next());
        } else {
            write_letter(&mut out, letter, &parts);
        }
    }

    out
}

fn text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
}

fn number(out: &mut Vec<u8>, number: impl itoa::Integer) {
    text(out, itoa::Buffer::new().format(number));
}

fn two(out: &mut Vec<u8>, number: u32) {
    out.push(b'0' + (number / 10 % 10) as u8);
    out.push(b'0' + (number % 10) as u8);
}

/// The year in four digits, with its sign where it is negative, or `signed` asks for it.
fn year(out: &mut Vec<u8>, year: i64, signed: bool) {
    if year < 0 {
        out.push(b'-');
    } else if signed {
        out.push(b'+');
    }
    let mut buffer = itoa::Buffer::new();
    let digits = buffer.format(year.unsigned_abs());
    out.extend_from_slice(&b"0000"[digits.len().min(4)..]);
    text(out, digits);
}

/// The year as `c` and `r` write it, whose sign counts among its four places.
fn padded_year(out: &mut Vec<u8>, year: i64) {
    let written = write!(out, "{year:04}");
    debug_assert!(written.is_ok(), "a Vec takes every write");
}

fn write_letter(out: &mut Vec<u8>, letter: u8, parts: &Parts) {
    let day_name = DAYS[parts.weekday as usize];
    let month_name = MONTHS[parts.month as usize - 1];
    let twelve = (parts.hour + 11) % 12 + 1;
    match letter {
        b'd' => two(out, parts.day),
        b'D' => text(out, &day_name[..3]),
        b'j' => number(out, parts.day),
        b'l' => text(out, day_name),
        b'N' => number(out, (parts.weekday + 6) % 7 + 1),
        b'S' => text(
            out,
            match parts.day {
                1 | 21 | 31 => "st",
                2 | 22 => "nd",
                3 | 23 => "rd",
                _ => "th",
            },
        ),
        b'w' => number(out, parts.weekday),
        b'z' => number(out, parts.yearday),
        b'W' => two(out, iso_week(parts).0),
        b'o' => number(out, iso_week(parts).1),
        b'F' => text(out, month_name),
        b'm' => two(out, parts.month),
        b'M' => text(out, &month_name[..3]),
        b'n' => number(out, parts.month),
        b't' => {
            let days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            number(out, days[parts.month as usize - 1] + u32::from(parts.month == 2 && is_leap(parts.year)));
        }
        b'L' => out.push(if is_leap(parts.year) { b'1' } else { b'0' }),
        b'X' => year(out, parts.year, true),
        b'x' => year(out, parts.year, parts.year >= 10_000),
        b'Y' => year(out, parts.year, false),
        b'y' => {
            let written = write!(out, "{:02}", parts.year.wrapping_rem(100));
            debug_assert!(written.is_ok(), "a Vec takes every write");
        }
        b'a' => text(out, if parts.hour >= 12 { "pm" } else { "am" }),
        b'A' => text(out, if parts.hour >= 12 { "PM" } else { "AM" }),
        b'B' => {
            // Swatch time counts from UTC+1, in thousandths of a day.
            let mut tenths = (parts.timestamp.wrapping_rem(86_400) + 3600) * 10;
            if tenths < 0 {
                tenths += 864_000;
            }
            let beat = (tenths.unsigned_abs() / 864 % 1000) as u32;
            out.push(b'0' + (beat / 100) as u8);
            two(out, beat);
        }
        b'g' => number(out, twelve),
        b'G' => number(out, parts.hour),
        b'h' => two(out, twelve),
        b'H' => two(out, parts.hour),
        b'i' => two(out, parts.minute),
        b's' => two(out, parts.second),
        b'u' => text(out, "000000"),
        b'v' => text(out, "000"),
        b'e' => text(out, "UTC"),
        b'T' => text(out, "GMT"),
        b'I' | b'Z' => out.push(b'0'),
        b'O' => text(out, "+0000"),
        b'P' => text(out, "+00:00"),
        b'p' => out.push(b'Z'),
        b'c' => {
            padded_year(out, parts.year);
            for (before, part) in
                [(b'-', parts.month), (b'-', parts.day), (b'T', parts.hour), (b':', parts.minute), (b':', parts.second)]
            {
                out.push(before);
                two(out, part);
            }
            text(out, "+00:00");
        }
        b'r' => {
            text(out, &day_name[..3]);
            text(out, ", ");
            two(out, parts.day);
            out.push(b' ');
            text(out, &month_name[..3]);
            out.push(b' ');
            padded_year(out, parts.year);
            for (before, part) in [(b' ', parts.hour), (b':', parts.minute), (b':', parts.second)] {
                out.push(before);
                two(out, part);
            }
            text(out, " +0000");
        }
        b'U' => number(out, parts.timestamp),
        other => out.push(other),
    }
}
