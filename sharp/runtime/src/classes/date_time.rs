//! ext/date's `DateTime`, `DateTimeImmutable`, `DateTimeZone` and `DateInterval`, whose objects each hold a time or
//! an interval of timelib's, which src/engine/date.c builds and changes as php_date.c does.

use std::cell::Cell;
use std::cmp::Ordering;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_longlong;
use std::ffi::c_void;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use super::reflection_class::passed;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::date;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::shared;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

unsafe extern "C" {
    fn sharp_date_zone_new(name: *const c_char) -> *mut c_void;
    fn sharp_date_new(
        text: *const u8,
        length: usize,
        format: *const c_char,
        seconds: c_longlong,
        microseconds: c_longlong,
        zone: *const c_void,
        fallback: *mut c_void,
        message: *mut [u8; 256],
    ) -> *mut c_void;
    fn sharp_date_modify(time: *mut c_void, text: *const u8, length: usize, message: *mut [u8; 256]) -> c_int;
    fn sharp_date_set_date(time: *mut c_void, year: c_longlong, month: c_longlong, day: c_longlong);
    fn sharp_date_set_time(
        time: *mut c_void,
        hour: c_longlong,
        minute: c_longlong,
        second: c_longlong,
        microsecond: c_longlong,
    );
    fn sharp_date_set_timestamp(time: *mut c_void, timestamp: c_longlong);
    fn sharp_date_set_microsecond(time: *mut c_void, microsecond: c_longlong);
    fn sharp_date_set_zone(time: *mut c_void, zone: *const c_void);
    fn sharp_date_zone_of(time: *const c_void) -> *mut c_void;
    fn sharp_date_clone(time: *const c_void) -> *mut c_void;
    fn sharp_date_free(time: *mut c_void);
    fn sharp_date_last_count(warnings: c_int) -> c_int;
    fn sharp_date_last_at(warnings: c_int, at: c_int, message: *mut *const c_char) -> c_int;
    fn sharp_interval_new(text: *const u8, length: usize, message: *mut [u8; 256]) -> *mut c_void;
    fn sharp_interval_said(text: *const u8, length: usize, message: *mut [u8; 256]) -> *mut c_void;
    fn sharp_date_diff(from: *mut c_void, to: *mut c_void) -> *mut c_void;
    fn sharp_date_move(time: *mut *mut c_void, interval: *mut c_void, civil: c_int, back: c_int) -> c_int;
    fn sharp_interval_part(interval: *mut c_void, part: c_int) -> c_longlong;
    fn sharp_interval_set(interval: *mut c_void, part: c_int, value: c_longlong);
    fn sharp_interval_free(interval: *mut c_void);
    fn sharp_interval_clone(interval: *mut c_void) -> *mut c_void;
    fn sharp_date_read(
        time: *const c_void,
        timestamp: *mut c_longlong,
        microsecond: *mut c_longlong,
        offset: *mut c_longlong,
        summer: *mut c_int,
        kind: *mut c_int,
        abbreviation: *mut *const c_char,
        name: *mut *const c_char,
        buffer: *mut [u8; 16],
    );
}

/// A time of timelib's, which this alone holds. Adding an interval gives another in its place.
struct Moment(Cell<*mut c_void>);

impl Moment {
    fn new(time: *mut c_void) -> Self {
        Self(Cell::new(time))
    }

    fn time(&self) -> *mut c_void {
        self.0.get()
    }
}

impl Drop for Moment {
    fn drop(&mut self) {
        // SAFETY: timelib made it, and nothing else holds it.
        unsafe { sharp_date_free(self.time()) };
    }
}

/// An interval of timelib's, which this alone holds.
struct Span {
    interval: *mut c_void,
    /// Whether it moves a time on the calendar, as `diff`'s does, and not by the clock on the wall.
    civil: bool,
    /// The text `createFromDateString` made it from, which PHP writes in place of its parts.
    said: Option<Vec<u8>>,
}

impl Drop for Span {
    fn drop(&mut self) {
        // SAFETY: timelib made it, and nothing else holds it.
        unsafe { sharp_interval_free(self.interval) };
    }
}

/// The classes' names, which what only writes an object reads with no class.
const NAME: &[u8] = b"DateTime";
const IMMUTABLE_NAME: &[u8] = b"DateTimeImmutable";
const ZONE_NAME: &[u8] = b"DateTimeZone";
const INTERVAL_NAME: &[u8] = b"DateInterval";

static TABLE: Table = Table::built_in::<Moment>();
static IMMUTABLE_TABLE: Table = Table::built_in::<Moment>();
static ZONE_TABLE: Table = Table::built_in::<Moment>();
static INTERVAL_TABLE: Table = Table::built_in::<Span>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: NAME,
    table: &TABLE,
    make: construct,
    methods: &[
        (b"format", format),
        (b"getTimestamp", get_timestamp),
        (b"getMicrosecond", get_microsecond),
        (b"getOffset", get_offset),
        (b"getTimezone", get_timezone),
        (b"modify", modify),
        (b"setDate", set_date),
        (b"setTime", set_time),
        (b"setMicrosecond", set_microsecond),
        (b"setTimestamp", set_timestamp),
        (b"setTimezone", set_timezone),
        (b"diff", diff),
        (b"add", add),
        (b"sub", sub),
        (b"__serialize", serialized),
        (b"__unserialize", unserialized),
    ],
    statics: &[
        (b"createFromFormat", from_format),
        (b"createFromTimestamp", from_timestamp),
        (b"createFromImmutable", copy_of),
        (b"createFromInterface", copy_of),
        (b"getLastErrors", last_errors),
        (b"__set_state", state),
    ],
};

pub(crate) static IMMUTABLE_CLASS: BuiltIn = BuiltIn {
    name: IMMUTABLE_NAME,
    table: &IMMUTABLE_TABLE,
    make: construct_immutable,
    methods: CLASS.methods,
    statics: &[
        (b"createFromFormat", immutable_from_format),
        (b"createFromTimestamp", immutable_from_timestamp),
        (b"createFromMutable", immutable_copy_of),
        (b"createFromInterface", immutable_copy_of),
        (b"getLastErrors", last_errors),
        (b"__set_state", immutable_state),
    ],
};

pub(crate) static ZONE_CLASS: BuiltIn = BuiltIn {
    name: ZONE_NAME,
    table: &ZONE_TABLE,
    make: construct_zone,
    methods: &[
        (b"getName", get_name),
        (b"getOffset", get_zone_offset),
        (b"__serialize", serialized),
        (b"__unserialize", unserialized),
    ],
    statics: &[(b"__set_state", zone_state), (b"listAbbreviations", listed_abbreviations)],
};

pub(crate) static INTERVAL_CLASS: BuiltIn = BuiltIn {
    name: INTERVAL_NAME,
    table: &INTERVAL_TABLE,
    make: construct_interval,
    methods: &[(b"format", format_interval), (b"__serialize", serialized), (b"__unserialize", unserialized)],
    statics: &[(b"createFromDateString", interval_said), (b"__set_state", interval_state)],
};

/// An interval's properties, in PHP's order, each with its place in timelib's parts.
const PARTS: [&[u8]; 9] = [b"y", b"m", b"d", b"h", b"i", b"s", b"f", b"invert", b"days"];

/// The interval's property of the name, or none where it has no such property.
pub(crate) fn interval_property(object: &Reference, name: &[u8]) -> Option<Mixed> {
    let span = object.held_by::<Span>(&INTERVAL_TABLE)?;
    let part = PARTS.iter().position(|&part| part == name)?;

    Some(property(span, part))
}

/// A date class's name, and the properties PHP writes an object of it by.
pub(crate) type Written = (&'static [u8], Vec<(&'static [u8], Mixed)>);

/// What `var_dump`, `serialize` and their like write of a date, a zone or an interval, or none for any other object.
pub(crate) fn properties(object: &Reference) -> Option<Written> {
    if let Some(span) = object.held_by::<Span>(&INTERVAL_TABLE) {
        return Some((INTERVAL_NAME, interval_properties(span)));
    }
    for (class, table) in [(NAME, &TABLE), (IMMUTABLE_NAME, &IMMUTABLE_TABLE), (ZONE_NAME, &ZONE_TABLE)] {
        let Some(held) = object.held_by::<Moment>(table) else {
            continue;
        };
        let time = read(held.time());
        let zone = [
            (b"timezone_type".as_slice(), Mixed::Int(time.kind.into())),
            (b"timezone".as_slice(), Mixed::String(Text::new(time.name.clone().into_bytes()))),
        ];
        if class == ZONE_NAME {
            return Some((class, zone.into()));
        }
        let at = (time.timestamp, time.microsecond);
        let offset = (time.offset, time.summer);
        let date = date::date_in(b"x-m-d H:i:s.u", at, offset, time.abbreviation, time.name);
        let mut properties = vec![(b"date".as_slice(), Mixed::String(Text::new(date)))];
        properties.extend(zone);

        return Some((class, properties));
    }

    None
}

/// Whether the class is one whose properties `properties` gives.
pub(crate) fn properties_of(class: &[u8]) -> bool {
    [NAME, IMMUTABLE_NAME, ZONE_NAME, INTERVAL_NAME].contains(&class)
}

fn interval_properties(span: &Span) -> Vec<(&'static [u8], Mixed)> {
    if let Some(said) = &span.said {
        let said = Mixed::String(Text::new(said.clone()));

        return vec![(b"from_string", Mixed::Bool(true)), (b"date_string", said)];
    }
    let mut properties: Vec<_> = PARTS.iter().enumerate().map(|(part, &name)| (name, property(span, part))).collect();
    properties.push((b"from_string", Mixed::Bool(false)));

    properties
}

/// The object of a date class that the properties `serialize` wrote say, or what PHP says where they say none.
pub(crate) fn restored(class: &[u8], data: &Array) -> Option<Result<Mixed, &'static str>> {
    let found = |name: &[u8]| {
        data.iter().find_map(|(key, value)| match key {
            Key::Text(key) if key.to_vec() == name => Some(value),
            _ => None,
        })
    };
    let text = |name: &[u8]| match found(name)? {
        Mixed::String(held) => Some(held.to_vec()),
        _ => None,
    };
    let zone = || {
        let name = std::ffi::CString::new(text(b"timezone")?).ok()?;
        if !matches!(found(b"timezone_type")?, Mixed::Int(1..=3)) {
            return None;
        }
        // SAFETY: the name ends in a NUL.
        let zone = unsafe { sharp_date_zone_new(name.as_ptr()) };

        (!zone.is_null()).then(|| zone_object(zone))
    };
    let moment = |table: &'static Table| {
        let zone = zone()?;
        let mut written = text(b"date")?;
        // A zone that has a name of its own is given beside the text, and any other is written in it.
        let named = matches!(found(b"timezone_type")?, Mixed::Int(3));
        if !named {
            written.push(b' ');
            written.extend(text(b"timezone")?);
        }
        let time = parsed(&written, None, named.then_some(&zone)).ok()?;

        Some(Mixed::Object(Reference::built_in(table, time)))
    };
    let interval = || {
        let from_string = matches!(found(b"from_string"), Some(Mixed::Bool(true)));
        let said = if from_string { Some(text(b"date_string")?) } else { None };
        let written = said.clone().unwrap_or_else(|| b"P0D".to_vec());
        let read = if from_string { sharp_interval_said } else { sharp_interval_new };
        let mut message = [0; 256];
        // SAFETY: the text holds its length, and the message takes 256 bytes.
        let interval = unsafe { read(written.as_ptr(), written.len(), &raw mut message) };
        if interval.is_null() {
            return None;
        }
        let civil = matches!(found(b"days"), Some(Mixed::Int(_)));
        let object = Reference::built_in(&INTERVAL_TABLE, Span { interval, civil, said });
        if !from_string {
            for &part in &PARTS[..8] {
                if let Some(value) = found(part) {
                    set_interval_property(&object, part, value);
                }
            }
            let days = found(b"days").map_or(-9_999_999, |value| match value {
                Mixed::Int(days) => days,
                _ => -9_999_999,
            });
            // SAFETY: the interval is timelib's, and `days` is one of its parts.
            unsafe { sharp_interval_set(interval, 8, days) };
        }

        Some(Mixed::Object(object))
    };
    let (name, made) = if class.eq_ignore_ascii_case(CLASS.name) {
        ("Invalid serialization data for DateTime object", moment(&TABLE))
    } else if class.eq_ignore_ascii_case(IMMUTABLE_CLASS.name) {
        ("Invalid serialization data for DateTimeImmutable object", moment(&IMMUTABLE_TABLE))
    } else if class.eq_ignore_ascii_case(ZONE_CLASS.name) {
        ("Invalid serialization data for DateTimeZone object", zone())
    } else if class.eq_ignore_ascii_case(INTERVAL_CLASS.name) {
        ("Invalid serialization data for DateInterval object", interval())
    } else {
        return None;
    };

    Some(made.ok_or(name))
}

unsafe extern "C" fn serialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some(Mixed::Object(object)) = values.first() else {
        panic!("a method of a date class runs on its object");
    };
    Words::new(Mixed::Array(array(object).unwrap_or_default()))
}

/// `__unserialize`, which has the object hold what the properties say in place of what it held.
unsafe extern "C" fn unserialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let (Some(Mixed::Object(object)), Some(Mixed::Array(data))) = (values.first(), values.get(1)) else {
        return thrown(b"typeerror", "__unserialize(): Argument #1 ($data) must be of type array");
    };
    let Some((class, _)) = properties(object) else {
        panic!("a method of a date class runs on its object");
    };
    let fresh = match restored(class, data) {
        Some(Ok(Mixed::Object(fresh))) => fresh,
        Some(Err(why)) => return thrown(b"error", why),
        _ => return Words::new(Mixed::Null),
    };
    for table in [&TABLE, &IMMUTABLE_TABLE, &ZONE_TABLE] {
        if let (Some(held), Some(made)) = (object.held_by::<Moment>(table), fresh.held_by::<Moment>(table)) {
            held.0.swap(&made.0);
        }
    }
    if let Some(made) = fresh.held_by::<Span>(&INTERVAL_TABLE) {
        for (part, &name) in PARTS[..8].iter().enumerate() {
            let _ = set_interval_property(object, name, property(made, part));
        }
    }

    Words::new(Mixed::Null)
}

/// `__set_state`, which makes an object of the class from the properties, as `var_export` writes them.
///
/// # Safety
///
/// As a call by name.
unsafe fn made_from(class: &[u8], arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some(Mixed::Array(data)) = values.first() else {
        return thrown(b"typeerror", "__set_state(): Argument #1 ($array) must be of type array");
    };

    match restored(class, data) {
        Some(Ok(made)) => Words::new(made),
        Some(Err(why)) => thrown(b"error", why),
        None => Words::new(Mixed::Null),
    }
}

unsafe extern "C" fn state(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { made_from(CLASS.name, arguments, count) }
}

unsafe extern "C" fn immutable_state(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { made_from(IMMUTABLE_CLASS.name, arguments, count) }
}

unsafe extern "C" fn zone_state(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { made_from(ZONE_CLASS.name, arguments, count) }
}

unsafe extern "C" fn listed_abbreviations(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));

    Words::new(Mixed::Array(date::timezone_abbreviations_list()))
}

unsafe extern "C" fn interval_state(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { made_from(INTERVAL_CLASS.name, arguments, count) }
}

/// What `(array)` and `json_encode` give of a date, a zone or an interval, or none for any other object.
pub(crate) fn array(object: &Reference) -> Option<Array> {
    let mut held = Array::new();
    for (name, value) in properties(object)?.1 {
        held.insert(Key::Text(Text::new(name.to_vec())), value);
    }

    Some(held)
}

/// Writes the interval's property of the name, or gives the value back where it has no such property to write.
#[expect(clippy::float_arithmetic, reason = "`f` is the fraction of a second")]
pub(crate) fn set_interval_property(object: &Reference, name: &[u8], value: Mixed) -> Option<Mixed> {
    let Some(span) = object.held_by::<Span>(&INTERVAL_TABLE) else {
        return Some(value);
    };
    let Some(part) = PARTS.iter().position(|&part| part == name).filter(|&part| part < 8) else {
        return Some(value);
    };
    let written = match (&value, part) {
        (Mixed::Float(seconds), 6) => (seconds * 1_000_000.0) as i64,
        (Mixed::Int(seconds), 6) => seconds.saturating_mul(1_000_000),
        _ => integer(std::slice::from_ref(&value), 0),
    };
    // SAFETY: the interval is timelib's, and the part is one of its parts.
    unsafe { sharp_interval_set(span.interval, part as c_int, written) };

    None
}

#[expect(clippy::float_arithmetic, reason = "`f` is the fraction of a second")]
fn property(span: &Span, part: usize) -> Mixed {
    // SAFETY: the interval is timelib's, and the part is one of its parts.
    let value = unsafe { sharp_interval_part(span.interval, part as c_int) };
    match part {
        6 => Mixed::Float(value as f64 / 1_000_000.0),
        // timelib's `TIMELIB_UNSET` is -9999999: only `diff` counts the days.
        8 if value == -9_999_999 => Mixed::Bool(false),
        _ => Mixed::Int(value),
    }
}

fn interval_object(interval: *mut c_void, civil: bool) -> Mixed {
    Mixed::Object(Reference::built_in(&INTERVAL_TABLE, Span { interval, civil, said: None }))
}

/// The object that holds a date's time: the date itself, or the one an object of a class that extends a date keeps.
fn dated(object: &Reference) -> Option<Reference> {
    followed(object, |object| held(object).is_some())
}

/// The object that holds what `holds` looks for: the object itself, or the one an object of a class that extends a
/// built-in class keeps.
fn followed(object: &Reference, holds: impl Fn(&Reference) -> bool) -> Option<Reference> {
    if holds(object) {
        return Some(object.clone());
    }
    let Some(Mixed::Object(kept)) = names::field(object, b"sharpHeld") else {
        return None;
    };

    holds(&kept).then_some(kept)
}

fn held(object: &Reference) -> Option<&Moment> {
    object.held_by::<Moment>(&TABLE).or_else(|| object.held_by::<Moment>(&IMMUTABLE_TABLE))
}

/// PHP's `clone` of a date, a zone or an interval, or none for any other object.
pub(crate) fn cloned(object: &Reference) -> Option<Mixed> {
    for table in [&TABLE, &IMMUTABLE_TABLE, &ZONE_TABLE] {
        if let Some(held) = object.held_by::<Moment>(table) {
            // SAFETY: the time is timelib's.
            let copy = Moment::new(unsafe { sharp_date_clone(held.time()) });

            return Some(Mixed::Object(Reference::built_in(table, copy)));
        }
    }
    let span = object.held_by::<Span>(&INTERVAL_TABLE)?;
    // SAFETY: the interval is timelib's.
    let copy = unsafe { sharp_interval_clone(span.interval) };

    let copy = Span { interval: copy, civil: span.civil, said: span.said.clone() };

    Some(Mixed::Object(Reference::built_in(&INTERVAL_TABLE, copy)))
}

/// How two dates compare, by their instants, or none where either is no date.
pub(crate) fn compared(one: &Reference, two: &Reference) -> Option<Ordering> {
    let instant = |object: &Reference| {
        let object = dated(object)?;
        let time = read(held(&object)?.time());

        Some((time.timestamp, time.microsecond))
    };

    Some(instant(one)?.cmp(&instant(two)?))
}

/// What timelib reads of a time.
struct Read {
    /// PHP's `timezone_type`: 1 is an offset, 2 an abbreviation, and 3 a name of the time zone database.
    kind: c_int,
    timestamp: i64,
    microsecond: u32,
    offset: i64,
    summer: bool,
    abbreviation: String,
    name: String,
}

/// An offset as `+05:30`, the name of a zone that is an offset alone.
fn written(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.unsigned_abs() / 60;

    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

fn read(time: *mut c_void) -> Read {
    let (mut timestamp, mut microsecond, mut offset) = (0, 0, 0);
    let (mut summer, mut kind, mut buffer) = (0, 0, [0; 16]);
    let (mut abbreviation, mut name) = (std::ptr::null(), std::ptr::null());
    // SAFETY: the time is timelib's, and each place takes what its type says.
    unsafe {
        sharp_date_read(
            time,
            &raw mut timestamp,
            &raw mut microsecond,
            &raw mut offset,
            &raw mut summer,
            &raw mut kind,
            &raw mut abbreviation,
            &raw mut name,
            &raw mut buffer,
        );
    }
    // A zone's kind 1 is an offset alone, which its offset names.
    let copied = |held: *const c_char| {
        if kind == 1 {
            return written(offset);
        }

        // SAFETY: each ends in a NUL, and lives as long as the time and the buffer.
        unsafe { CStr::from_ptr(held) }.to_string_lossy().into_owned()
    };
    let (mut abbreviation, name) = (copied(abbreviation), copied(name));
    // PHP writes the abbreviation of an offset alone as `GMT+0530`.
    if kind == 1 {
        abbreviation = format!("GMT{}", name.replace(':', ""));
    }
    let microsecond = u32::try_from(microsecond).unwrap_or(0);

    Read { kind, timestamp, microsecond, offset, summer: summer != 0, abbreviation, name }
}

fn zone_object(zone: *mut c_void) -> Mixed {
    Mixed::Object(Reference::built_in(&ZONE_TABLE, Moment::new(zone)))
}

/// `clone` of a date or an interval that a built-in class written in PHP holds, as compiled code calls it.
///
/// # Safety
///
/// `value` points at the words of a value, which the call borrows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_date_copy(value: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let value = unsafe { shared::read(value) };
    let Mixed::Object(object) = &value else {
        return Words::new(value);
    };

    Words::new(cloned(object).unwrap_or(value))
}

/// timelib's zone of a value that is a `DateTimeZone`, which lives as long as the value does.
fn zone_of(value: &Mixed) -> Option<*mut c_void> {
    let Mixed::Object(object) = value else {
        return None;
    };
    let kept = followed(object, |object| object.held_by::<Moment>(&ZONE_TABLE).is_some())?;

    kept.held_by::<Moment>(&ZONE_TABLE).map(Moment::time)
}

/// The name of the zone a value holds, where it is a `DateTimeZone`.
pub(super) fn zone_name(value: &Mixed) -> Option<Vec<u8>> {
    zone_of(value).map(|zone| read(zone).name.as_bytes().to_vec())
}

/// The instant of a date, in milliseconds, where the value is one.
#[expect(clippy::float_arithmetic, reason = "ICU counts an instant in a `double` of milliseconds")]
pub(super) fn millis(value: &Mixed) -> Option<f64> {
    let Mixed::Object(object) = value else {
        return None;
    };
    let kept = dated(object)?;
    let time = read(held(&kept)?.time());

    Some((time.timestamp as f64).mul_add(1000.0, time.microsecond as f64 / 1000.0))
}

/// `DateTimeZone::getOffset`: the zone's offset from UTC, in seconds, at the instant of the date.
unsafe extern "C" fn get_zone_offset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let date = match values.get(1) {
        Some(Mixed::Object(date)) => dated(date),
        _ => None,
    };
    let (Some(zone), Some(date)) = (values.first().and_then(zone_of), date.as_ref().and_then(held)) else {
        return thrown(
            b"typeerror",
            "DateTimeZone::getOffset(): Argument #1 ($datetime) must be of type DateTimeInterface",
        );
    };
    // SAFETY: the time is timelib's, and the copy is this function's alone.
    let moved = Moment::new(unsafe { sharp_date_clone(date.time()) });
    // SAFETY: both are timelib's.
    unsafe { sharp_date_set_zone(moved.time(), zone) };

    Words::new(Mixed::Int(read(moved.time()).offset))
}

/// The object that holds a value's interval, where it is a `DateInterval`. An object of a class that extends one has
/// the parts as its own properties, which the interval it keeps takes first.
fn spanned(value: &Mixed) -> Option<Reference> {
    let Mixed::Object(object) = value else {
        return None;
    };
    let kept = followed(object, |object| object.held_by::<Span>(&INTERVAL_TABLE).is_some())?;
    if object.held_by::<Span>(&INTERVAL_TABLE).is_none() {
        for &part in &PARTS[..8] {
            if let Some(value) = names::field(object, part) {
                set_interval_property(&kept, part, value);
            }
        }
    }

    Some(kept)
}

fn thrown(class: &[u8], message: &str) -> Words {
    assert!(names::raise(class, message), "{message}");

    Words::default()
}

/// The message a C function wrote.
fn said(message: &[u8; 256]) -> String {
    let end = message.iter().position(|&byte| byte == 0).unwrap_or(message.len());

    String::from_utf8_lossy(&message[..end]).into_owned()
}

fn integer(values: &[Mixed], at: usize) -> i64 {
    match values.get(at) {
        Some(Mixed::Int(value)) => *value,
        Some(Mixed::Float(value)) => *value as i64,
        _ => 0,
    }
}

fn string(values: &[Mixed], at: usize) -> Vec<u8> {
    match values.get(at) {
        None | Some(Mixed::Null) => Vec::new(),
        Some(value) => crate::mixed::text_of(value, &mut |_| {}).to_vec(),
    }
}

/// The time the text says now, in the zone given where there is one, read by the format where there is one. Gives the
/// parse's message where the text is no time.
fn parsed(written: &[u8], format: Option<&CStr>, zone: Option<&Mixed>) -> Result<Moment, String> {
    let zone = zone.and_then(zone_of).unwrap_or(std::ptr::null_mut());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    let mut message = [0; 256];
    // Reading by a format, timelib reads the NUL that ends a PHP string.
    let ended = [written, &[0]].concat();
    // SAFETY: the text ends in a NUL after its length, the format ends in one or is null, the zones are timelib's or
    // null, and the message takes 256 bytes.
    let time = unsafe {
        sharp_date_new(
            ended.as_ptr(),
            written.len(),
            format.map_or(std::ptr::null(), CStr::as_ptr),
            seconds,
            i64::from(now.subsec_micros()),
            zone,
            date::default_tz(),
            &raw mut message,
        )
    };
    if time.is_null() {
        return Err(said(&message));
    }

    Ok(Moment::new(time))
}

fn made(words: &[Words], table: &'static Table) -> Words {
    let values = taken(words);
    match parsed(&string(&values, 0), None, values.get(1)) {
        Ok(time) => Words::new(Mixed::Object(Reference::built_in(table, time))),
        Err(message) => thrown(b"datemalformedstringexception", &message),
    }
}

/// `createFromFormat`: false where the text is not as the format says.
fn formatted(words: &[Words], table: &'static Table) -> Words {
    let values = taken(words);
    let Ok(format) = std::ffi::CString::new(string(&values, 0)) else {
        return thrown(
            b"valueerror",
            "DateTime::createFromFormat(): Argument #1 ($format) must not contain any null bytes",
        );
    };
    let time = parsed(&string(&values, 1), Some(&format), values.get(2));

    Words::new(time.map_or(Mixed::Bool(false), |time| Mixed::Object(Reference::built_in(table, time))))
}

unsafe extern "C" fn from_format(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    formatted(unsafe { passed(arguments, count) }, &TABLE)
}

unsafe extern "C" fn immutable_from_format(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    formatted(unsafe { passed(arguments, count) }, &IMMUTABLE_TABLE)
}

/// `createFromTimestamp`: the time of the seconds since 1970, with its fraction of a second, at offset `+00:00`.
#[expect(clippy::float_arithmetic, reason = "PHP rounds a float's fraction to microseconds")]
fn stamped(words: &[Words], table: &'static Table, class: &str) -> Words {
    let values = taken(words);
    let (seconds, microsecond) = match values.first() {
        Some(Mixed::Float(timestamp)) => {
            let seconds = timestamp.trunc();
            let mut microsecond = ((timestamp % 1.0) * 1_000_000.0).round() as i64;
            // `i64::MAX` rounds up to the first `f64` that no `i64` holds.
            if !(seconds >= i64::MIN as f64 && seconds < i64::MAX as f64) {
                let written = crate::format::sprintf(b"%g", &[Mixed::Float(*timestamp)], &mut |_| {});
                let written = written.unwrap_or_default();
                let message = format!(
                    "{class}::createFromTimestamp(): Argument #1 ($timestamp) must be a finite number between {} and \
                     {}.999999, {} given",
                    i64::MIN,
                    i64::MAX,
                    String::from_utf8_lossy(&written),
                );

                return thrown(b"daterangeerror", &message);
            }
            let mut seconds = seconds as i64;
            if microsecond.abs() == 1_000_000 {
                seconds += microsecond.signum();
                microsecond = 0;
            }
            if microsecond < 0 {
                seconds -= 1;
                microsecond += 1_000_000;
            }

            (seconds, microsecond)
        }
        _ => (integer(&values, 0), 0),
    };
    match parsed(format!("@{seconds}").as_bytes(), None, None) {
        Ok(time) => {
            // SAFETY: the time is timelib's.
            unsafe { sharp_date_set_microsecond(time.time(), microsecond) };

            Words::new(Mixed::Object(Reference::built_in(table, time)))
        }
        Err(message) => thrown(b"datemalformedstringexception", &message),
    }
}

unsafe extern "C" fn from_timestamp(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    stamped(unsafe { passed(arguments, count) }, &TABLE, "DateTime")
}

unsafe extern "C" fn immutable_from_timestamp(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    stamped(unsafe { passed(arguments, count) }, &IMMUTABLE_TABLE, "DateTimeImmutable")
}

/// An object of the table with the time and zone of the date passed.
fn copied(words: &[Words], table: &'static Table) -> Words {
    let values = taken(words);
    let object = match values.first() {
        Some(Mixed::Object(object)) => dated(object),
        _ => None,
    };
    let Some(held) = object.as_ref().and_then(held) else {
        return thrown(b"typeerror", "A date is made from a DateTimeInterface");
    };
    // SAFETY: the time is timelib's.
    let copy = Moment::new(unsafe { sharp_date_clone(held.time()) });

    Words::new(Mixed::Object(Reference::built_in(table, copy)))
}

unsafe extern "C" fn copy_of(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    copied(unsafe { passed(arguments, count) }, &TABLE)
}

unsafe extern "C" fn immutable_copy_of(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    copied(unsafe { passed(arguments, count) }, &IMMUTABLE_TABLE)
}

/// `getLastErrors`: the warnings and errors of the last parse by their places, or false where it had none.
unsafe extern "C" fn last_errors(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let mut read = Array::new();
    for (warnings, count_name, list_name) in
        [(1, b"warning_count".as_slice(), b"warnings".as_slice()), (0, b"error_count", b"errors")]
    {
        // SAFETY: it reads what this thread's last parse kept.
        let found = unsafe { sharp_date_last_count(warnings) };
        if found < 0 {
            return Words::new(Mixed::Bool(false));
        }
        let mut messages = Array::new();
        for at in 0..found {
            let mut message = std::ptr::null();
            // SAFETY: the place is below the count.
            let position = unsafe { sharp_date_last_at(warnings, at, &raw mut message) };
            // SAFETY: the message ends in a NUL, and lives until the next parse.
            let message = unsafe { CStr::from_ptr(message) }.to_bytes();
            messages.insert(Key::Word(position.into()), Mixed::String(Text::new(message.to_vec())));
        }
        messages_into(&mut read, count_name, list_name, found, messages);
    }

    Words::new(Mixed::Array(read))
}

fn messages_into(read: &mut Array, count_name: &[u8], list_name: &[u8], count: c_int, messages: Array) {
    read.insert(Key::Text(Text::new(count_name.to_vec())), Mixed::Int(count.into()));
    read.insert(Key::Text(Text::new(list_name.to_vec())), Mixed::Array(messages));
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    made(unsafe { passed(arguments, count) }, &TABLE)
}

unsafe extern "C" fn construct_immutable(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    made(unsafe { passed(arguments, count) }, &IMMUTABLE_TABLE)
}

unsafe extern "C" fn construct_zone(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let name = string(&values, 0);
    let ended = std::ffi::CString::new(name.clone()).ok();
    // SAFETY: the name ends in a NUL.
    let zone = ended.map_or(std::ptr::null_mut(), |ended| unsafe { sharp_date_zone_new(ended.as_ptr()) });
    if zone.is_null() {
        let name = String::from_utf8_lossy(&name);
        let message = format!("DateTimeZone::__construct(): Unknown or bad timezone ({name})");

        return thrown(b"dateinvalidtimezoneexception", &message);
    }

    Words::new(zone_object(zone))
}

/// Calls `answer` with the time the method's object holds, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&Moment, &[Mixed]) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of DateTime runs on its object");
    };
    let held = object.held_by::<Moment>(&TABLE).or_else(|| object.held_by::<Moment>(&IMMUTABLE_TABLE));
    let Some(held) = held else {
        panic!("a method of DateTime runs on its object");
    };

    answer(held, &values.collect::<Vec<_>>())
}

/// Changes the object's time and gives it, or changes a copy and gives that for a `DateTimeImmutable`. `change`
/// answers whether it did.
fn changed(words: &[Words], change: impl FnOnce(&Moment, &[Mixed], &str) -> bool) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of DateTime runs on its object");
    };
    let values: Vec<Mixed> = values.collect();
    if let Some(held) = object.held_by::<Moment>(&TABLE) {
        let done = change(held, &values, "DateTime");

        return Words::new(if done { Mixed::Object(object.clone()) } else { Mixed::Bool(false) });
    }
    let Some(held) = object.held_by::<Moment>(&IMMUTABLE_TABLE) else {
        panic!("a method of DateTime runs on its object");
    };
    // SAFETY: the time is timelib's.
    let copy = Moment::new(unsafe { sharp_date_clone(held.time()) });
    if !change(&copy, &values, "DateTimeImmutable") {
        return Words::new(Mixed::Bool(false));
    }

    Words::new(Mixed::Object(Reference::built_in(&IMMUTABLE_TABLE, copy)))
}

unsafe extern "C" fn format(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let time = read(held.time());
        let at = (time.timestamp, time.microsecond);
        let zone = (time.offset, time.summer);

        text(&date::date_in(&string(values, 0), at, zone, time.abbreviation, time.name))
    })
}

unsafe extern "C" fn get_timestamp(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Int(read(held.time()).timestamp)))
}

unsafe extern "C" fn get_microsecond(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        Words::new(Mixed::Int(i64::from(read(held.time()).microsecond)))
    })
}

unsafe extern "C" fn get_offset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Int(read(held.time()).offset)))
}

unsafe extern "C" fn get_timezone(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        // SAFETY: the time is timelib's.
        Words::new(zone_object(unsafe { sharp_date_zone_of(held.time()) }))
    })
}

unsafe extern "C" fn modify(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values, class| {
        let written = string(values, 0);
        let mut message = [0; 256];
        // SAFETY: the time is timelib's, the text holds its length, and the message takes 256 bytes.
        let done = unsafe { sharp_date_modify(time.time(), written.as_ptr(), written.len(), &raw mut message) };
        if done == 0 {
            let message = format!("{class}::modify(): {}", said(&message));
            thrown(b"datemalformedstringexception", &message);
        }

        done != 0
    })
}

unsafe extern "C" fn set_date(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values, _| {
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_date(time.time(), integer(values, 0), integer(values, 1), integer(values, 2)) };

        true
    })
}

unsafe extern "C" fn set_time(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values, _| {
        let [hour, minute, second, microsecond] = [0, 1, 2, 3].map(|at| integer(values, at));
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_time(time.time(), hour, minute, second, microsecond) };

        true
    })
}

unsafe extern "C" fn set_microsecond(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values, class| {
        let microsecond = integer(values, 0);
        if !(0..=999_999).contains(&microsecond) {
            let message = format!(
                "{class}::setMicrosecond(): Argument #1 ($microsecond) must be between 0 and 999999, {microsecond} given"
            );
            thrown(b"daterangeerror", &message);

            return false;
        }
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_microsecond(time.time(), microsecond) };

        true
    })
}

unsafe extern "C" fn set_timestamp(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values, _| {
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_timestamp(time.time(), integer(values, 0)) };

        true
    })
}

unsafe extern "C" fn set_timezone(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values, _| {
        let Some(zone) = values.first().and_then(zone_of) else {
            return false;
        };
        // SAFETY: both are timelib's.
        unsafe { sharp_date_set_zone(time.time(), zone) };

        true
    })
}

unsafe extern "C" fn get_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let value = values.next().unwrap_or(Mixed::Null);
    let Some(zone) = zone_of(&value) else {
        panic!("a method of DateTimeZone runs on its object");
    };

    text(read(zone).name.as_bytes())
}

unsafe extern "C" fn diff(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let Some(Mixed::Object(other)) = values.first() else {
            return thrown(
                b"typeerror",
                "DateTime::diff(): Argument #1 ($targetObject) must be of type DateTimeInterface",
            );
        };
        let other = dated(other);
        let Some(other) = other.as_ref().and_then(self::held) else {
            return thrown(
                b"typeerror",
                "DateTime::diff(): Argument #1 ($targetObject) must be of type DateTimeInterface",
            );
        };
        // SAFETY: both are timelib's.
        let interval = unsafe { sharp_date_diff(held.time(), other.time()) };
        if matches!(values.get(1), Some(Mixed::Bool(true))) {
            // SAFETY: the interval is timelib's, and its eighth part says whether it goes back.
            unsafe { sharp_interval_set(interval, 7, 0) };
        }

        Words::new(interval_object(interval, true))
    })
}

fn moved(words: &[Words], back: bool) -> Words {
    changed(words, |time, values, class| {
        let kept = values.first().and_then(spanned);
        let span = kept.as_ref().and_then(|object| object.held_by::<Span>(&INTERVAL_TABLE));
        let Some(span) = span else {
            let name = if back { "sub" } else { "add" };
            let message = format!("{class}::{name}(): Argument #1 ($interval) must be of type DateInterval");
            thrown(b"typeerror", &message);
            return false;
        };
        let mut held = time.time();
        // SAFETY: both are timelib's, and the time it gives takes the old one's place.
        let done = unsafe { sharp_date_move(&raw mut held, span.interval, c_int::from(span.civil), c_int::from(back)) };
        time.0.set(held);
        if done == 0 {
            let message = "Only non-special relative time specifications are supported for subtraction";
            names::warn(&format!("{class}::sub(): {message}"));
        }

        true
    })
}

unsafe extern "C" fn add(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    moved(unsafe { passed(arguments, count) }, false)
}

unsafe extern "C" fn sub(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    moved(unsafe { passed(arguments, count) }, true)
}

unsafe extern "C" fn construct_interval(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let written = string(&taken(unsafe { passed(arguments, count) }), 0);
    let mut message = [0; 256];
    // SAFETY: the text holds its length, and the message takes 256 bytes.
    let interval = unsafe { sharp_interval_new(written.as_ptr(), written.len(), &raw mut message) };
    if interval.is_null() {
        return thrown(b"datemalformedintervalstringexception", &said(&message));
    }

    Words::new(interval_object(interval, false))
}

unsafe extern "C" fn interval_said(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let written = string(&values, 0);
    let mut message = [0; 256];
    // SAFETY: the text holds its length, and the message takes 256 bytes.
    let interval = unsafe { sharp_interval_said(written.as_ptr(), written.len(), &raw mut message) };
    if interval.is_null() {
        return thrown(b"datemalformedintervalstringexception", &said(&message));
    }
    let span = Span { interval, civil: false, said: Some(written) };

    Words::new(Mixed::Object(Reference::built_in(&INTERVAL_TABLE, span)))
}

/// php_date.c's `date_interval_format`.
fn interval_written(format: &[u8], span: &Span) -> Vec<u8> {
    // SAFETY: the interval is timelib's, and each part is one of its parts.
    let part = |at: c_int| unsafe { sharp_interval_part(span.interval, at) };
    let back = part(7) != 0;
    let mut out = Vec::new();
    let mut bytes = format.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let Some(letter) = bytes.next() else {
            break;
        };
        let at = match letter.to_ascii_lowercase() {
            b'y' => Some(0),
            b'm' => Some(1),
            b'd' => Some(2),
            b'h' => Some(3),
            b'i' => Some(4),
            b's' => Some(5),
            b'f' => Some(6),
            _ => None,
        };
        let written = match (letter, at) {
            (b'F', _) => format!("{:06}", part(6)),
            (b'Y' | b'M' | b'D' | b'H' | b'I' | b'S', Some(at)) => format!("{:02}", part(at)),
            (b'y' | b'm' | b'd' | b'h' | b'i' | b's' | b'f', Some(at)) => part(at).to_string(),
            (b'a', _) if part(8) == -9_999_999 => "(unknown)".to_string(),
            (b'a', _) => part(8).to_string(),
            (b'r', _) => (if back { "-" } else { "" }).to_string(),
            (b'R', _) => (if back { "-" } else { "+" }).to_string(),
            (b'%', _) => "%".to_string(),
            _ => {
                out.extend([b'%', letter]);
                continue;
            }
        };
        out.extend(written.bytes());
    }

    out
}

unsafe extern "C" fn format_interval(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let value = values.next().unwrap_or(Mixed::Null);
    let span = match &value {
        Mixed::Object(object) => object.held_by::<Span>(&INTERVAL_TABLE),
        _ => None,
    };
    let Some(span) = span else {
        panic!("a method of DateInterval runs on its object");
    };

    text(&interval_written(&string(&values.collect::<Vec<_>>(), 0), span))
}
