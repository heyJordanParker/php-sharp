//! A value of PostgreSQL's binary format as the text PostgreSQL writes of it, which is what PDO gives.
//!
//! The client asks for every result in binary, so each function here is the type's output function. A type with none,
//! as `money` or `point`, passes as its bytes.

#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

use std::fmt::Write as _;
use std::net::Ipv4Addr;
use std::net::Ipv6Addr;

use tokio_postgres::types::Kind;
use tokio_postgres::types::Type;

/// The text of a value of `kind` whose bytes are `raw`.
pub fn written(kind: &Type, raw: &[u8]) -> Vec<u8> {
    let text = match (kind, kind.kind()) {
        (&Type::INT2_VECTOR | &Type::OID_VECTOR, Kind::Array(element)) => {
            return vector(element, raw);
        }
        (_, Kind::Array(element)) => return array(element, raw),
        (&Type::BOOL, _) => if raw == [1] { "t" } else { "f" }.to_owned(),
        (&Type::INT2 | &Type::INT4 | &Type::INT8, _) => integer(raw).to_string(),
        (&Type::OID, _) => (integer(raw) & 0xFFFF_FFFF).to_string(),
        (&Type::FLOAT4, _) => float4(raw),
        (&Type::FLOAT8, _) => float8(raw),
        (&Type::NUMERIC, _) => numeric(raw),
        (&Type::TIMESTAMPTZ, _) => timestamp(integer(raw), true),
        (&Type::TIMESTAMP, _) => timestamp(integer(raw), false),
        (&Type::DATE, _) => date(integer(raw)),
        (&Type::TIME, _) => time_of_day(integer(raw)),
        (&Type::TIMETZ, _) => zoned_time(raw),
        (&Type::INTERVAL, _) => interval(raw),
        (&Type::INET | &Type::CIDR, _) => address(raw),
        (&Type::MACADDR | &Type::MACADDR8, _) => hardware_address(raw),
        (&Type::UUID, _) => uuid(raw),
        (&Type::JSONB, _) => return raw.get(1..).unwrap_or_default().to_vec(),
        _ => return raw.to_vec(),
    };

    text.into_bytes()
}

/// A signed integer from its bytes, the most significant first.
pub fn integer(bytes: &[u8]) -> i64 {
    let sign = if bytes.first().is_some_and(|byte| *byte & 0x80 != 0) {
        -1
    } else {
        0
    };

    bytes
        .iter()
        .fold(sign, |value, byte| (value << 8) | i64::from(*byte))
}

/// A `float4` as its shortest text, which names the float PHP holds.
pub fn float4(raw: &[u8]) -> String {
    let value = f32::from_be_bytes(raw.try_into().unwrap_or_default());

    float_text(
        value.is_finite().then(|| format!("{value:e}")),
        f64::from(value),
        6,
    )
}

fn float8(raw: &[u8]) -> String {
    let value = f64::from_be_bytes(raw.try_into().unwrap_or_default());

    float_text(value.is_finite().then(|| format!("{value:e}")), value, 15)
}

/// PostgreSQL's shortest text of a float, with an exponent below 1e-4 and from `digits` digits on.
fn float_text(shortest: Option<String>, value: f64, digits: i32) -> String {
    let Some(shortest) = shortest else {
        return match value {
            f64::INFINITY => "Infinity",
            f64::NEG_INFINITY => "-Infinity",
            _ => "NaN",
        }
        .to_owned();
    };
    let (mantissa, exponent) = shortest.split_once('e').unwrap_or((&shortest, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if exponent < -4 || exponent >= digits {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.unsigned_abs());
    }
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let figures: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let whole = usize::try_from(exponent + 1).unwrap_or(0);
    if whole == 0 {
        let zeros = "0".repeat(usize::try_from(-exponent - 1).unwrap_or(0));
        return format!("{sign}0.{zeros}{figures}");
    }
    if figures.len() <= whole {
        return format!("{sign}{figures}{}", "0".repeat(whole - figures.len()));
    }
    let (before, after) = figures.split_at(whole);

    format!("{sign}{before}.{after}")
}

/// A `numeric` as its text, with its scale's digits.
fn numeric(raw: &[u8]) -> String {
    let word = |at: usize| {
        u16::from_be_bytes([
            raw.get(at).copied().unwrap_or(0),
            raw.get(at + 1).copied().unwrap_or(0),
        ])
    };
    let count = usize::from(word(0));
    let weight = i32::from(word(2).cast_signed());
    let sign = word(4);
    let scale = usize::from(word(6));
    match sign {
        0xC000 => return "NaN".to_owned(),
        0xD000 => return "Infinity".to_owned(),
        0xF000 => return "-Infinity".to_owned(),
        _ => {}
    }
    let group = |at: i32| {
        usize::try_from(at)
            .ok()
            .filter(|at| *at < count)
            .map_or(0, |at| word(8 + at * 2))
    };
    let mut text = if sign == 0x4000 {
        "-".to_owned()
    } else {
        String::new()
    };
    if weight < 0 {
        text.push('0');
    } else {
        let _ = write!(text, "{}", group(0));
        for at in 1..=weight {
            let _ = write!(text, "{:04}", group(at));
        }
    }
    if scale > 0 {
        let mut fraction = String::new();
        let mut at = weight + 1;
        while fraction.len() < scale {
            let _ = write!(fraction, "{:04}", group(at));
            at += 1;
        }
        fraction.truncate(scale);
        text.push('.');
        text.push_str(&fraction);
    }

    text
}

const SECOND: i64 = 1_000_000;

const DAY: i64 = 86_400 * SECOND;

/// The date `days` after 2000-01-01, and ` BC` for one before the year 1.
fn calendar(days: i64) -> (String, &'static str) {
    let shifted = days + 10_957 + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (year, era) = if year > 0 {
        (year, "")
    } else {
        (1 - year, " BC")
    };

    (format!("{year:04}-{month:02}-{day:02}"), era)
}

fn date(days: i64) -> String {
    match days {
        0x7FFF_FFFF => "infinity".to_owned(),
        -0x8000_0000 => "-infinity".to_owned(),
        _ => {
            let (date, era) = calendar(days);
            format!("{date}{era}")
        }
    }
}

/// A timestamp as PostgreSQL's ISO output in UTC gives it, with `+00` for one with a time zone.
fn timestamp(micros: i64, zoned: bool) -> String {
    match micros {
        i64::MAX => return "infinity".to_owned(),
        i64::MIN => return "-infinity".to_owned(),
        _ => {}
    }
    let (date, era) = calendar(micros.div_euclid(DAY));
    let time = time_of_day(micros.rem_euclid(DAY));
    let zone = if zoned { "+00" } else { "" };

    format!("{date} {time}{zone}{era}")
}

/// A length of time, with no sign, as `04:05:06.5`.
fn time_of_day(micros: i64) -> String {
    let micros = micros.unsigned_abs();
    let seconds = micros / 1_000_000;
    let fraction = micros % 1_000_000;
    let mut text = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if fraction != 0 {
        let digits = format!("{fraction:06}");
        let _ = write!(text, ".{}", digits.trim_end_matches('0'));
    }

    text
}

/// A `timetz`, whose zone is in seconds west of UTC.
fn zoned_time(raw: &[u8]) -> String {
    let micros = integer(raw.get(..8).unwrap_or_default());
    let west = integer(raw.get(8..).unwrap_or_default());
    let sign = if west <= 0 { '+' } else { '-' };
    let offset = west.unsigned_abs();
    let mut text = format!("{}{sign}{:02}", time_of_day(micros), offset / 3600);
    if offset % 3600 != 0 {
        let _ = write!(text, ":{:02}", offset / 60 % 60);
    }
    if offset % 60 != 0 {
        let _ = write!(text, ":{:02}", offset % 60);
    }

    text
}

/// An `interval` in PostgreSQL's own style, as `1 year -2 days +03:00:00`.
fn interval(raw: &[u8]) -> String {
    let micros = integer(raw.get(..8).unwrap_or_default());
    let days = integer(raw.get(8..12).unwrap_or_default());
    let months = integer(raw.get(12..).unwrap_or_default());
    let (least, most) = (i64::from(i32::MIN), i64::from(i32::MAX));
    if (micros, days, months) == (i64::MAX, most, most) {
        return "infinity".to_owned();
    }
    if (micros, days, months) == (i64::MIN, least, least) {
        return "-infinity".to_owned();
    }
    let mut text = String::new();
    let mut after_a_negative = false;
    for (value, unit) in [(months / 12, "year"), (months % 12, "mon"), (days, "day")] {
        if value == 0 {
            continue;
        }
        let space = if text.is_empty() { "" } else { " " };
        let plus = if after_a_negative && value > 0 { "+" } else { "" };
        let plural = if value == 1 { "" } else { "s" };
        let _ = write!(text, "{space}{plus}{value} {unit}{plural}");
        after_a_negative = value < 0;
    }
    if text.is_empty() || micros != 0 {
        let space = if text.is_empty() { "" } else { " " };
        let sign = match (micros < 0, after_a_negative) {
            (true, _) => "-",
            (false, true) => "+",
            (false, false) => "",
        };
        let _ = write!(text, "{space}{sign}{}", time_of_day(micros));
    }

    text
}

/// An `inet` or a `cidr`: its family, its mask's bits, whether it is a `cidr`, and its address after its length.
fn address(raw: &[u8]) -> String {
    let (bits, network) = (raw.get(1).copied().unwrap_or(0), raw.get(2) == Some(&1));
    let bytes = raw.get(4..).unwrap_or_default();
    let (mut text, most) = match <[u8; 4]>::try_from(bytes) {
        Ok(four) => (Ipv4Addr::from(four).to_string(), 32),
        Err(_) => (ipv6(bytes.try_into().unwrap_or([0; 16])), 128),
    };
    if network || bits != most {
        let _ = write!(text, "/{bits}");
    }

    text
}

/// PostgreSQL also writes the last four bytes of an address after 96 zero bits in dotted form.
fn ipv6(bytes: [u8; 16]) -> String {
    match bytes {
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, a, b, c, d] if a != 0 || b != 0 => {
            format!("::{}", Ipv4Addr::new(a, b, c, d))
        }
        _ => Ipv6Addr::from(bytes).to_string(),
    }
}

fn hardware_address(raw: &[u8]) -> String {
    let pairs: Vec<String> = raw.iter().map(|byte| format!("{byte:02x}")).collect();

    pairs.join(":")
}

fn uuid(raw: &[u8]) -> String {
    let mut text = String::with_capacity(36);
    for (position, byte) in raw.iter().enumerate() {
        if matches!(position, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }

    text
}

/// The next `count` bytes of `rest`, which it then no longer holds.
fn take<'a>(rest: &mut &'a [u8], count: usize) -> &'a [u8] {
    let (taken, left) = rest.split_at(count.min(rest.len()));
    *rest = left;

    taken
}

/// The lengths and lower bounds of an array's dimensions, and its elements, each after its length.
fn dimensions(raw: &[u8]) -> (Vec<(i64, i64)>, &[u8]) {
    let mut rest = raw;
    let count = integer(take(&mut rest, 4));
    take(&mut rest, 8);
    let dimensions = (0..count)
        .map(|_| (integer(take(&mut rest, 4)), integer(take(&mut rest, 4))))
        .collect();

    (dimensions, rest)
}

/// The next element of an array as its text, or none for a null.
fn element(kind: &Type, rest: &mut &[u8]) -> Option<Vec<u8>> {
    let length = usize::try_from(integer(take(rest, 4))).ok()?;
    let raw = take(rest, length);
    if *kind != Type::BYTEA {
        return Some(written(kind, raw));
    }
    let mut hex = "\\x".to_owned();
    for byte in raw {
        let _ = write!(hex, "{byte:02x}");
    }

    Some(hex.into_bytes())
}

/// An array as `{1,2}`, its lower bounds before it when one is not 1.
fn array(kind: &Type, raw: &[u8]) -> Vec<u8> {
    let (dimensions, mut rest) = dimensions(raw);
    if dimensions.is_empty() {
        return b"{}".to_vec();
    }
    let mut out = Vec::new();
    if dimensions.iter().any(|(_, lower)| *lower != 1) {
        for (length, lower) in &dimensions {
            out.extend_from_slice(format!("[{lower}:{}]", lower + length - 1).as_bytes());
        }
        out.push(b'=');
    }
    braced(&mut out, kind, &dimensions, &mut rest);

    out
}

fn braced(out: &mut Vec<u8>, kind: &Type, dimensions: &[(i64, i64)], rest: &mut &[u8]) {
    let Some(((length, _), inner)) = dimensions.split_first() else {
        return;
    };
    out.push(b'{');
    for at in 0..*length {
        if at > 0 {
            out.push(b',');
        }
        if !inner.is_empty() {
            braced(out, kind, inner, rest);
            continue;
        }
        match element(kind, rest) {
            Some(text) => quoted(out, &text),
            None => out.extend_from_slice(b"NULL"),
        }
    }
    out.push(b'}');
}

/// An element, in quotes when bare it would read as something else.
fn quoted(out: &mut Vec<u8>, text: &[u8]) {
    let bare = !text.is_empty()
        && !text.eq_ignore_ascii_case(b"null")
        && !text
            .iter()
            .any(|byte| b"{},\"\\ \t\n\r\x0b\x0c".contains(byte));
    if bare {
        out.extend_from_slice(text);
        return;
    }
    out.push(b'"');
    for byte in text {
        if matches!(byte, b'"' | b'\\') {
            out.push(b'\\');
        }
        out.push(*byte);
    }
    out.push(b'"');
}

/// An `int2vector` or an `oidvector` as `1 2`.
fn vector(kind: &Type, raw: &[u8]) -> Vec<u8> {
    let (dimensions, mut rest) = dimensions(raw);
    let length = dimensions.first().map_or(0, |(length, _)| *length);
    let elements: Vec<Vec<u8>> = (0..length)
        .filter_map(|_| element(kind, &mut rest))
        .collect();

    elements.join(&b' ')
}
