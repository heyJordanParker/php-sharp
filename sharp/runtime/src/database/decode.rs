//! PostgreSQL's binary format, and each value of it as PDO's pgsql driver gives it.

#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

use std::fmt::Write as _;

use tokio_postgres::types::Type;

use crate::mixed::Mixed;

/// A signed integer from its bytes, the most significant first.
pub(super) fn integer(bytes: &[u8]) -> i64 {
    let sign = if bytes.first().is_some_and(|byte| *byte & 0x80 != 0) { -1 } else { 0 };

    bytes.iter().fold(sign, |value, byte| (value << 8) | i64::from(*byte))
}

/// A value from its bytes and its column's type, or as its text for a type that is not built in.
pub(super) fn decoded(kind: Option<&Type>, raw: &[u8]) -> Mixed {
    let Some(kind) = kind else {
        return Mixed::text(raw);
    };
    match *kind {
        Type::BOOL => Mixed::Bool(raw.first() == Some(&1)),
        Type::INT2 | Type::INT4 | Type::INT8 => Mixed::Int(integer(raw)),
        Type::OID => Mixed::Int(integer(raw) & 0xFFFF_FFFF),
        Type::FLOAT4 => Mixed::Float(f64::from(f32::from_be_bytes(raw.try_into().unwrap_or_default()))),
        Type::FLOAT8 => Mixed::Float(f64::from_be_bytes(raw.try_into().unwrap_or_default())),
        Type::NUMERIC => Mixed::text(numeric(raw).as_bytes()),
        Type::TIMESTAMPTZ => Mixed::text(timestamp(integer(raw), true).as_bytes()),
        Type::TIMESTAMP => Mixed::text(timestamp(integer(raw), false).as_bytes()),
        Type::DATE => Mixed::text(date(integer(raw)).as_bytes()),
        Type::TIME => Mixed::text(time_of_day(integer(raw)).as_bytes()),
        Type::JSONB => Mixed::text(raw.get(1..).unwrap_or_default()),
        Type::UUID => {
            let mut text = String::with_capacity(36);
            for (position, byte) in raw.iter().enumerate() {
                if matches!(position, 4 | 6 | 8 | 10) {
                    text.push('-');
                }
                let _ = write!(text, "{byte:02x}");
            }

            Mixed::text(text.as_bytes())
        }
        _ => Mixed::text(raw),
    }
}

/// PostgreSQL's binary `numeric` as its text, with its scale's digits.
fn numeric(raw: &[u8]) -> String {
    let word =
        |at: usize| u16::from_be_bytes([raw.get(at).copied().unwrap_or(0), raw.get(at + 1).copied().unwrap_or(0)]);
    let count = usize::from(word(0));
    let weight = i32::from(word(2).cast_signed());
    let sign = word(4);
    let scale = usize::from(word(6));
    if sign == 0xC000 {
        return "NaN".to_owned();
    }
    let group = |at: i32| usize::try_from(at).ok().filter(|at| *at < count).map_or(0, |at| word(8 + at * 2));
    let mut text = if sign == 0x4000 { "-".to_owned() } else { String::new() };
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

const DAY: i64 = 86_400_000_000;

/// The date `days` after 2000-01-01.
fn date(days: i64) -> String {
    match days {
        0x7FFF_FFFF => return "infinity".to_owned(),
        -0x8000_0000 => return "-infinity".to_owned(),
        _ => {}
    }
    let shifted = days + 10_957 + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!("{year:04}-{month:02}-{day:02}")
}

fn time_of_day(micros: i64) -> String {
    let seconds = micros / 1_000_000;
    let fraction = micros.rem_euclid(1_000_000);
    let mut text = format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds / 60).rem_euclid(60), seconds.rem_euclid(60));
    if fraction != 0 {
        let digits = format!("{fraction:06}");
        let _ = write!(text, ".{}", digits.trim_end_matches('0'));
    }

    text
}

/// A timestamp as PostgreSQL's ISO output in UTC gives it, with `+00` for one with a time zone.
fn timestamp(micros: i64, zoned: bool) -> String {
    match micros {
        i64::MAX => return "infinity".to_owned(),
        i64::MIN => return "-infinity".to_owned(),
        _ => {}
    }
    let zone = if zoned { "+00" } else { "" };

    format!("{} {}{zone}", date(micros.div_euclid(DAY)), time_of_day(micros.rem_euclid(DAY)))
}
