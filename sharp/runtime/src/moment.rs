//! Reads and writes days and times of day as ISO 8601 writes them, for `Date`, `TimeOfDay`, `DateTime` and `Instant`.

use std::mem::ManuallyDrop;

use crate::builtin::MaybeInt;
use crate::value::Text;

/// The seconds of a day.
const DAY: i64 = 86_400;

fn maybe(found: Option<i64>) -> MaybeInt {
    MaybeInt { value: found.unwrap_or_default(), there: found.is_some() }
}

/// The number that digits alone write.
fn number(digits: &[u8]) -> Option<i64> {
    digits.iter().try_fold(0, |whole, byte| byte.is_ascii_digit().then(|| whole * 10 + i64::from(byte - b'0')))
}

/// The number of two digits, where it is at most `most`.
fn pair(tens: u8, ones: u8, most: i64) -> Option<i64> {
    number(&[tens, ones]).filter(|value| *value <= most)
}

/// The eight digits of a day such as `2026-10-22`.
fn digits_of(text: &[u8]) -> Option<i64> {
    match *text {
        [a, b, c, d, b'-', e, f, b'-', g, h] => number(&[a, b, c, d, e, f, g, h]),
        _ => None,
    }
}

/// The days from 1970 to a day of the calendar such as `2026-10-22`.
fn day_of(text: &[u8]) -> Option<i64> {
    let digits = digits_of(text)?;
    let (year, month, day) = (digits / 10_000, (digits / 100).rem_euclid(100), digits.rem_euclid(100));
    let every = |years: i64| year.rem_euclid(years) == 0;
    let leaps = every(4) && (!every(100) || every(400));
    let last = match month {
        2 => 28 + i64::from(leaps),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=12).contains(&month) || !(1..=last).contains(&day) {
        return None;
    }
    // Years begin in March here, so a leap day is the last one of its year.
    let shifted = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let leap_days = shifted.div_euclid(4) - shifted.div_euclid(100) + shifted.div_euclid(400);

    Some(shifted * 365 + leap_days + of_year - 719_468)
}

/// The year, the month and the day so many days after 1970 began.
fn civil(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let (era, of_era) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };

    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// The seconds of a time of day such as `21:30`, `21:30:05` or `21:30:05.25`, and what the text has after it.
fn clock(text: &[u8]) -> Option<(i64, bool, &[u8])> {
    let [a, b, b':', c, d, rest @ ..] = text else {
        return None;
    };
    let minutes = pair(*a, *b, 23)? * 60 + pair(*c, *d, 59)?;
    let [b':', e, f, rest @ ..] = rest else {
        return Some((minutes * 60, false, rest));
    };
    let seconds = minutes * 60 + pair(*e, *f, 59)?;
    let [b'.', fraction @ ..] = rest else {
        return Some((seconds, true, rest));
    };
    let count = fraction.iter().take_while(|byte| byte.is_ascii_digit()).count();

    (1..=9).contains(&count).then(|| (seconds, true, &fraction[count..]))
}

/// The seconds an offset such as `+03:00` is ahead of UTC, and 0 for `Z`.
fn offset(text: &[u8]) -> Option<i64> {
    match *text {
        [b'Z'] => Some(0),
        [sign @ (b'+' | b'-'), a, b, b':', c, d] => {
            let seconds = pair(a, b, 18)? * 3600 + pair(c, d, 59)? * 60;

            Some(if sign == b'-' { -seconds } else { seconds })
        }
        _ => None,
    }
}

/// The eight digits of a day as ISO 8601 writes it, such as `2026-10-22`, or null for a text of another form.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_date_digits(text: ManuallyDrop<Text>) -> MaybeInt {
    maybe(digits_of(&text))
}

/// The day of a year that is written already, as ISO 8601 writes it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_date_joined(year: ManuallyDrop<Text>, month: i64, day: i64) -> Text {
    let ([a, b], [c, d]) = (two(month), two(day));

    Text::of_parts([&year[..], &[b'-', a, b, b'-', c, d]].into_iter())
}

/// The second since 1970 of a text such as `2026-10-22T18:30:00Z`, or null for one of another form.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_instant_read(text: ManuallyDrop<Text>) -> MaybeInt {
    let read = || {
        let (day, rest) = text.split_at_checked(10)?;
        let (seconds, true, rest) = clock(rest.strip_prefix(b"T")?)? else {
            return None;
        };

        Some(day_of(day)? * DAY + seconds - offset(rest)?)
    };

    maybe(read())
}

/// The second of a clock since 1970 of a text such as `2026-10-22 21:30:00` or `2026-10-22T21:30`, or null for one of
/// another form.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_moment_read(text: ManuallyDrop<Text>) -> MaybeInt {
    let read = || {
        let (day, rest) = text.split_at_checked(10)?;
        let (seconds, _, b"") = clock(rest.strip_prefix(b"T").or_else(|| rest.strip_prefix(b" "))?)? else {
            return None;
        };

        Some(day_of(day)? * DAY + seconds)
    };

    maybe(read())
}

/// The second of the day of a text such as `21:30:00`, or null for one of another form.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_clock_read(text: ManuallyDrop<Text>) -> MaybeInt {
    maybe(clock(&text).and_then(|(seconds, _, rest)| rest.is_empty().then_some(seconds)))
}

/// The seconds the offset at the end of an instant's text is ahead of UTC.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_read(text: ManuallyDrop<Text>) -> i64 {
    text.last_chunk::<6>().and_then(|last| offset(last)).unwrap_or(0)
}

/// The nanoseconds a time writes after its point, or 0 where it has none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_fraction_read(text: ManuallyDrop<Text>) -> i64 {
    let Some(point) = text.iter().position(|byte| *byte == b'.') else {
        return 0;
    };
    let digits = text[point + 1..].iter().take(9).take_while(|byte| byte.is_ascii_digit());
    let (value, count) = digits.fold((0, 0), |(value, count), byte| (value * 10 + i64::from(byte - b'0'), count + 1));

    value * 10i64.pow(9 - count)
}

fn two(value: i64) -> [u8; 2] {
    let value = value.rem_euclid(100) as u8;

    [b'0' + value / 10, b'0' + value % 10]
}

/// Writes a time of day from the start of `text`, and gives the bytes it took.
fn write_clock(text: &mut [u8; 18], seconds: i64, nanosecond: i64) -> usize {
    let hours = seconds / 3600;
    let ([a, b], [c, d], [e, f]) = (two(hours), two(seconds / 60 - hours * 60), two(seconds.rem_euclid(60)));
    text[..8].copy_from_slice(&[a, b, b':', c, d, b':', e, f]);
    if nanosecond == 0 {
        return 8;
    }
    text[8] = b'.';
    let mut rest = nanosecond;
    for digit in text[9..].iter_mut().rev() {
        *digit = b'0' + rest.rem_euclid(10) as u8;
        rest /= 10;
    }

    // As many digits as milliseconds, microseconds or nanoseconds need.
    if nanosecond % 1_000_000 == 0 {
        12
    } else if nanosecond % 1_000 == 0 {
        15
    } else {
        18
    }
}

/// A second of a day and a nanosecond of it, such as `21:30:00.250`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_clock_text(seconds: i64, nanosecond: i64) -> Text {
    let mut text = [0; 18];
    let length = write_clock(&mut text, seconds, nanosecond);

    Text::copied(&text[..length])
}

/// A second of a clock since 1970, in a year of four digits, and a nanosecond of it, with a text between the day and the
/// time and one after them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_moment_text(
    seconds: i64,
    nanosecond: i64,
    between: ManuallyDrop<Text>,
    after: ManuallyDrop<Text>,
) -> Text {
    let (year, month, day) = civil(seconds.div_euclid(DAY));
    let ([a, b], [c, d], [e, f], [g, h]) = (two(year / 100), two(year), two(month), two(day));
    let date = [a, b, c, d, b'-', e, f, b'-', g, h];
    let mut time = [0; 18];
    let length = write_clock(&mut time, seconds.rem_euclid(DAY), nanosecond);

    Text::of_parts([&date[..], &between[..], &time[..length], &after[..]].into_iter())
}
