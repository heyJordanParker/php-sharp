//! ext/date's functions, over timelib and the timezone database PHP compiles in.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_longlong;
use std::ffi::c_void;
use std::io::Write as _;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::value::Key;
use crate::value::Text;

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

/// A time as its calendar parts.
struct Parts {
    timestamp: i64,
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    microsecond: u32,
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
        microsecond: 0,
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

/// A zone's offset from UTC, its summer time, its abbreviation and its name, at one time.
struct Zone {
    offset: i64,
    summer: bool,
    abbreviation: String,
    name: String,
}

thread_local! {
    /// The zone `date_default_timezone_set` named.
    static SET: RefCell<Option<Text>> = const { RefCell::new(None) };
    /// The zone `date.timezone` names, or else UTC, kept once checked until the setting changes.
    static SETTING: RefCell<Option<Text>> = const { RefCell::new(None) };
}

/// src/engine/date.c, over ext/date/lib.
mod timelib {
    use std::ffi::c_char;
    use std::ffi::c_int;
    use std::ffi::c_longlong;
    use std::ffi::c_uint;
    use std::ffi::c_void;

    unsafe extern "C" {
        pub(super) fn sharp_date_zone_valid(name: *const c_char) -> c_int;
        pub(super) fn timelib_timezone_id_from_abbr(
            abbreviation: *const c_char,
            offset: std::ffi::c_long,
            summer: c_int,
        ) -> *const c_char;
        pub(super) fn timelib_timezone_abbreviations_list() -> *const super::Abbreviated;
        pub(super) fn sharp_date_zone_read(
            name: *const c_char,
            rules: *mut *mut c_void,
            offset: *mut c_longlong,
            changes: *mut c_int,
        ) -> c_int;
        pub(super) fn sharp_date_zone_offset(
            rules: *mut c_void,
            timestamp: c_longlong,
            from: *mut c_longlong,
        ) -> c_longlong;
        pub(super) fn sharp_date_zone(name: *const c_char) -> *mut c_void;
        pub(super) fn sharp_date_offset(
            zone: *mut c_void,
            timestamp: c_longlong,
            offset: *mut c_longlong,
            summer: *mut c_int,
            abbreviation: *mut [u8; 16],
        );
        pub(super) fn sharp_date_strtotime(
            text: *const u8,
            length: usize,
            now: c_longlong,
            zone: *mut c_void,
            out: *mut c_longlong,
        ) -> c_int;
        pub(super) fn sharp_date_parse(
            format: *const c_char,
            text: *const u8,
            length: usize,
            into: *mut c_void,
            field: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_longlong, f64, *const c_char),
        );
        pub(super) fn sharp_date_mktime(
            zone: *mut c_void,
            now: c_longlong,
            fields: *const [c_longlong; 6],
            given: c_uint,
            out: *mut c_longlong,
        ) -> c_int;
    }
}

/// timelib's `timelib_tz_lookup_table`: a zone's abbreviation, the list of which ends at one with no name.
#[repr(C)]
struct Abbreviated {
    name: *const c_char,
    summer: c_int,
    offset: f32,
    zone: *const c_char,
}

/// PHP's `timezone_name_from_abbr`: the zone of the abbreviation, the offset and whether it is summer time, or none.
#[must_use]
pub fn timezone_name_from_abbr(abbreviation: &[u8], offset: i64, summer: i64) -> Option<&'static [u8]> {
    let abbreviation = CString::new(abbreviation.split(|&byte| byte == 0).next().unwrap_or_default()).ok()?;
    let summer = summer as c_int;
    // SAFETY: the abbreviation ends in a zero byte, and timelib gives a text of its own tables, or null.
    let zone =
        unsafe { timelib::timelib_timezone_id_from_abbr(abbreviation.as_ptr(), offset as std::ffi::c_long, summer) };

    // SAFETY: as above.
    (!zone.is_null()).then(|| unsafe { CStr::from_ptr(zone) }.to_bytes())
}

/// PHP's `timezone_abbreviations_list`: the zones of each abbreviation.
#[must_use]
pub fn timezone_abbreviations_list() -> Array {
    let mut listed = Array::new();
    // SAFETY: timelib's table is its own, and ends at an entry with no name.
    let mut entry = unsafe { timelib::timelib_timezone_abbreviations_list() };
    loop {
        // SAFETY: as above.
        let held = unsafe { &*entry };
        if held.name.is_null() {
            return listed;
        }
        // SAFETY: as above.
        let name = Key::Text(Text::new(unsafe { CStr::from_ptr(held.name) }.to_bytes().to_vec()));
        // SAFETY: as above.
        let zone = (!held.zone.is_null()).then(|| unsafe { CStr::from_ptr(held.zone) });
        let mut one = Array::new();
        one.insert(Key::Text(Text::new(b"dst".to_vec())), Mixed::Bool(held.summer != 0));
        one.insert(Key::Text(Text::new(b"offset".to_vec())), Mixed::Int(held.offset as i64));
        let zone = zone.map_or(Mixed::Null, |zone| Mixed::text(zone.to_bytes()));
        one.insert(Key::Text(Text::new(b"timezone_id".to_vec())), zone);
        let mut zones = match listed.get(&name) {
            Some(Mixed::Array(zones)) => zones,
            _ => Array::new(),
        };
        let place = i64::try_from(zones.len()).unwrap_or(i64::MAX);
        zones.insert(Key::Word(place), Mixed::Array(one));
        listed.insert(name, Mixed::Array(zones));
        // SAFETY: as above.
        entry = unsafe { entry.add(1) };
    }
}

/// PHP's `date_default_timezone_get`: the zone the program set, or else `date.timezone`, or else UTC.
#[must_use]
pub fn default_zone() -> Text {
    SET.with_borrow(Clone::clone)
        .unwrap_or_else(|| SETTING.with_borrow_mut(|kept| kept.get_or_insert_with(setting_zone).clone()))
}

fn setting_zone() -> Text {
    let setting = crate::ini::ini_get(b"date.timezone").filter(|name| std::str::from_utf8(name).is_ok() && valid(name));

    Text::new(setting.unwrap_or_else(|| b"UTC".to_vec()))
}

/// Drops the zone kept of `date.timezone`, which changed.
pub(crate) fn forget_setting_zone() {
    SETTING.set(None);
}

fn valid(name: &[u8]) -> bool {
    let name = CString::new(name.split(|&byte| byte == 0).next().unwrap_or_default()).unwrap_or_default();
    // SAFETY: the name ends in a NUL.
    unsafe { timelib::sharp_date_zone_valid(name.as_ptr()) != 0 }
}

/// What PHP's `DateTimeZone` of a name answers at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneAt {
    /// Its `getOffset`, the seconds it is ahead of UTC.
    pub offset: i64,
    /// Whether it has the database's rules, which an offset and an abbreviation have not.
    pub rules: bool,
    /// Whether its `getTransitions` lists a change.
    pub changes: bool,
}

/// What a zone's name says.
#[derive(Debug, Clone, Copy)]
enum Named {
    /// A zone of the database, with timelib's rules, which this thread keeps.
    Rules { rules: *mut c_void, changes: bool },
    /// An offset or an abbreviation.
    Fixed(i64),
}

/// Times in a row, both ends included, at which a zone has one offset.
#[derive(Debug, Clone, Copy)]
struct Span {
    from: i64,
    to: i64,
    offset: i64,
}

/// How far past a time a zone is asked whether it still has the same offset, in seconds.
const WEEK: i64 = 7 * 86_400;

/// How many spans of a zone are kept: of two years with a summer time each.
const SPANS: usize = 4;

/// A zone this thread has asked of.
struct Kept {
    named: Named,
    /// Whether the name is one of [`ALL_WITH_BC`], and the zone has the database's rules.
    listed: bool,
    /// The offsets it had last, so a time near another one costs no search of the rules, which write out the
    /// transitions of three years for a time past the last one the database lists.
    spans: Cell<[Span; SPANS]>,
}

impl Kept {
    fn new(name: &[u8], named: Named) -> Self {
        let listed = matches!(named, Named::Rules { .. }) && ALL_WITH_BC.iter().any(|one| one.as_bytes() == name);

        // A span that ends before it starts holds no time.
        Self { named, listed, spans: Cell::new([Span { from: 1, to: 0, offset: 0 }; SPANS]) }
    }

    /// The offset of a zone with the rules at the time.
    fn offset(&self, rules: *mut c_void, at: i64) -> i64 {
        let mut spans = self.spans.get();
        if let Some(span) = spans.iter().find(|span| (span.from..=span.to).contains(&at)) {
            return span.offset;
        }
        let asked = |at: i64| {
            let mut from = at;
            // SAFETY: the rules are timelib's, which this thread keeps as long as it runs, and `from` takes a time.
            let offset = unsafe { timelib::sharp_date_zone_offset(rules, at, &raw mut from) };

            (offset, from)
        };
        let (offset, from) = asked(at);
        let later = at.saturating_add(WEEK);
        let to = if asked(later).1 == from { later } else { at };
        // The span of this one grows, or else the oldest goes.
        let place = spans.iter().position(|span| span.from == from && span.to >= from).unwrap_or(SPANS - 1);
        let to = if spans[place].from == from { to.max(spans[place].to) } else { to };
        spans[..=place].rotate_right(1);
        spans[0] = Span { from, to, offset };
        self.spans.set(spans);

        offset
    }
}

thread_local! {
    /// Each name this thread has asked of, read once.
    static NAMED: RefCell<HashMap<Box<[u8]>, Kept, foldhash::fast::RandomState>> = RefCell::default();
}

fn read(name: &[u8]) -> Option<Named> {
    let name = CString::new(name).ok()?;
    let (mut rules, mut offset, mut changes) = (std::ptr::null_mut(), 0, 0);
    // SAFETY: the name ends in a NUL, and each place takes what its type says.
    let found =
        unsafe { timelib::sharp_date_zone_read(name.as_ptr(), &raw mut rules, &raw mut offset, &raw mut changes) };

    match found {
        1 => Some(Named::Rules { rules, changes: changes == 1 }),
        0 => Some(Named::Fixed(offset)),
        _ => None,
    }
}

/// PHP's `new DateTimeZone($name)` at `timestamp`, or none where the name says no zone.
#[must_use]
pub fn zone_of(name: &[u8], timestamp: i64) -> Option<ZoneAt> {
    // The zone most programs ask of, whose answer its name says.
    if name == b"UTC" {
        return Some(ZoneAt { offset: 0, rules: true, changes: false });
    }

    kept(name, |kept| match kept.named {
        Named::Rules { rules, changes } => ZoneAt { offset: kept.offset(rules, timestamp), rules: true, changes },
        Named::Fixed(offset) => ZoneAt { offset, rules: false, changes: false },
    })
}

/// Whether the time zone database has the name as it is written, with rules of its own.
#[must_use]
pub fn is_in_database(name: &[u8]) -> bool {
    name == b"UTC" || kept(name, |kept| kept.listed) == Some(true)
}

/// What `of` gives of the zone, which this thread keeps from its first use on, or none where the name says no zone.
fn kept<R>(name: &[u8], of: impl Fn(&Kept) -> R) -> Option<R> {
    NAMED.with_borrow(|kept| kept.get(name).map(&of)).or_else(|| {
        let kept = Kept::new(name, read(name)?);
        let answer = of(&kept);
        NAMED.with_borrow_mut(|named| named.insert(name.into(), kept));

        Some(answer)
    })
}

/// PHP's `date_default_timezone_set`: false for a name no zone has.
#[must_use]
pub fn set_default_zone(name: &[u8]) -> bool {
    let known = valid(name);
    if known {
        SET.set(Some(Text::new(name.to_vec())));
    }

    known
}

/// The default zone as timelib holds it.
fn held() -> (*mut c_void, String) {
    let name = default_zone();
    let ended = CString::new(&*name).unwrap_or_default();
    // SAFETY: the name ends in a NUL.
    let zone = unsafe { timelib::sharp_date_zone(ended.as_ptr()) };

    (zone, String::from_utf8_lossy(&name).into_owned())
}

fn zone_at(timestamp: i64) -> Zone {
    let (zone, name) = held();
    let (mut offset, mut summer, mut abbreviation) = (0, 0, [u8::MIN; 16]);
    if !zone.is_null() {
        // SAFETY: the zone is timelib's, and each place takes what its type says.
        unsafe {
            timelib::sharp_date_offset(zone, timestamp, &raw mut offset, &raw mut summer, &raw mut abbreviation);
        }
    }
    let written = abbreviation.split(|&byte| byte == 0).next().unwrap_or_default();

    Zone { offset, summer: summer != 0, abbreviation: String::from_utf8_lossy(written).into_owned(), name }
}

/// A time past what an int holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooFar;

/// PHP's `strtotime`: the time `text` says, counted from `now`, or none where it says none.
///
/// # Errors
///
/// Fails where the time is past what an int holds.
pub fn strtotime(text: &[u8], now: i64) -> Result<Option<i64>, TooFar> {
    if text.is_empty() {
        return Ok(None);
    }
    let (zone, _) = held();
    let mut found = 0;
    // SAFETY: the text holds its length, and the zone is timelib's.
    match unsafe { timelib::sharp_date_strtotime(text.as_ptr(), text.len(), now, zone, &raw mut found) } {
        0 => Ok(None),
        1 => Ok(Some(found)),
        _ => Err(TooFar),
    }
}

/// PHP's `date_parse`, or `date_parse_from_format` where there is a format: what the text says of a time.
#[must_use]
pub fn parse(format: Option<&[u8]>, text: &[u8]) -> Array {
    // Both are read to their first NUL, as C reads a format.
    let format = format
        .map(|format| CString::new(format.split(|&byte| byte == 0).next().unwrap_or_default()).unwrap_or_default());
    let format = format.as_ref().map_or(std::ptr::null(), |format| format.as_ptr());
    // The array that is filled is last, after those it goes into and their keys.
    let mut held: Vec<(Key, Array)> = vec![(Key::Word(0), Array::new())];
    let into = (&raw mut held).cast();
    // SAFETY: the format ends in a NUL, the text holds its length, and `into` is what `parsed` takes.
    unsafe { timelib::sharp_date_parse(format, text.as_ptr(), text.len(), into, parsed) };

    held.pop().map(|(_, array)| array).unwrap_or_default()
}

/// Puts one field `sharp_date_parse` tells into the array it fills.
unsafe extern "C" fn parsed(
    into: *mut c_void,
    name: *const c_char,
    kind: c_int,
    number: c_longlong,
    real: f64,
    text: *const c_char,
) {
    // SAFETY: `parse` passes its arrays, which nothing else reads while the text is parsed.
    let held = unsafe { &mut *into.cast::<Vec<(Key, Array)>>() };
    let key = if name.is_null() {
        Key::Word(number)
    } else {
        // SAFETY: a name ends in a NUL.
        let name = unsafe { CStr::from_ptr(name) };

        Key::Text(Text::new(name.to_bytes().to_vec()))
    };
    let value = match kind {
        0 => Mixed::Bool(number != 0),
        1 => Mixed::Int(number),
        2 => Mixed::Float(real),
        3 => {
            // SAFETY: a text field ends in a NUL.
            let text = unsafe { CStr::from_ptr(text) };

            Mixed::String(Text::new(text.to_bytes().to_vec()))
        }
        4 => return held.push((key, Array::new())),
        _ => {
            let Some((key, filled)) = held.pop() else {
                return;
            };
            if let Some((_, outer)) = held.last_mut() {
                outer.insert(key, Mixed::Array(filled));
            }

            return;
        }
    };
    if let Some((_, array)) = held.last_mut() {
        array.insert(key, value);
    }
}

/// PHP's `mktime`, or `gmmktime` with `utc`, over hour, minute, second, month, day and year. One left out is now's.
#[must_use]
pub fn mktime(fields: [Option<i64>; 6], utc: bool) -> Option<i64> {
    let zone = if utc { std::ptr::null_mut() } else { held().0 };
    let given = fields.iter().enumerate().filter(|(_, field)| field.is_some()).map(|(place, _)| 1 << place).sum();
    let fields = fields.map(Option::unwrap_or_default);
    let mut found = 0;
    // SAFETY: the zone is timelib's or null, and the six fields are read.
    let fits =
        unsafe { timelib::sharp_date_mktime(zone, crate::clock::time(), &raw const fields, given, &raw mut found) };

    (fits != 0).then_some(found)
}

/// PHP's `checkdate`.
#[must_use]
pub fn checkdate(month: i64, day: i64, year: i64) -> bool {
    let days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let last = usize::try_from(month - 1).ok().and_then(|at| days.get(at));

    (1..=0x7FFF).contains(&year)
        && last.is_some_and(|&last| (1..=last + i64::from(month == 2 && is_leap(year))).contains(&day))
}

/// PHP's `date`: `format` with each of its letters filled in from `timestamp` in the default zone.
#[must_use]
pub fn date(format: &[u8], timestamp: i64) -> Vec<u8> {
    let zone = zone_at(timestamp);

    formatted(format, timestamp, 0, Some(&zone))
}

/// The default zone as timelib holds it.
pub(crate) fn default_tz() -> *mut c_void {
    held().0
}

/// `format` filled in from a time in a zone whose offset, summer time, abbreviation and name are those given.
pub(crate) fn date_in(
    format: &[u8],
    (timestamp, microsecond): (i64, u32),
    (offset, summer): (i64, bool),
    abbreviation: String,
    name: String,
) -> Vec<u8> {
    formatted(format, timestamp, microsecond, Some(&Zone { offset, summer, abbreviation, name }))
}

/// PHP's `gmdate`: [`date`] in UTC.
#[must_use]
pub fn gmdate(format: &[u8], timestamp: i64) -> Vec<u8> {
    formatted(format, timestamp, 0, None)
}

fn formatted(format: &[u8], timestamp: i64, microsecond: u32, zone: Option<&Zone>) -> Vec<u8> {
    let offset = zone.map_or(0, |zone| zone.offset);
    let mut parts = parts(timestamp.saturating_add(offset));
    parts.timestamp = timestamp;
    parts.microsecond = microsecond;
    let mut out = Vec::with_capacity(format.len() * 4);
    let mut letters = format.iter();
    while let Some(&letter) = letters.next() {
        if letter == b'\\' {
            out.extend(letters.next());
        } else {
            write_letter(&mut out, letter, &parts, zone);
        }
    }

    out
}

/// The offset of a zone as `+hhmm`, with `between` its hours and minutes.
fn offset(out: &mut Vec<u8>, zone: Option<&Zone>, between: &str) {
    let seconds = zone.map_or(0, |zone| zone.offset);
    out.push(if seconds < 0 { b'-' } else { b'+' });
    let minutes = seconds.unsigned_abs() / 60;
    two(out, (minutes / 60) as u32);
    text(out, between);
    two(out, (minutes % 60) as u32);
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

fn write_letter(out: &mut Vec<u8>, letter: u8, parts: &Parts, zone: Option<&Zone>) {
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
        b'u' => {
            let written = write!(out, "{:06}", parts.microsecond);
            debug_assert!(written.is_ok(), "a Vec takes every write");
        }
        b'v' => {
            let written = write!(out, "{:03}", parts.microsecond / 1000);
            debug_assert!(written.is_ok(), "a Vec takes every write");
        }
        b'e' => text(out, zone.map_or("UTC", |zone| &zone.name)),
        b'T' => text(out, zone.map_or("GMT", |zone| &zone.abbreviation)),
        b'I' => out.push(if zone.is_some_and(|zone| zone.summer) { b'1' } else { b'0' }),
        b'Z' => number(out, zone.map_or(0, |zone| zone.offset)),
        b'O' => offset(out, zone, ""),
        b'P' => offset(out, zone, ":"),
        b'p' if zone.is_none_or(|zone| matches!(zone.abbreviation.as_str(), "UTC" | "Z" | "GMT+0000")) => {
            out.push(b'Z');
        }
        b'p' => offset(out, zone, ":"),
        b'c' => {
            padded_year(out, parts.year);
            for (before, part) in
                [(b'-', parts.month), (b'-', parts.day), (b'T', parts.hour), (b':', parts.minute), (b':', parts.second)]
            {
                out.push(before);
                two(out, part);
            }
            offset(out, zone, ":");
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
            out.push(b' ');
            offset(out, zone, "");
        }
        b'U' => number(out, parts.timestamp),
        other => out.push(other),
    }
}
