//! ext/date's `DateTime`, `DateTimeImmutable` and `DateTimeZone`, whose objects each hold a time of timelib's, which
//! src/engine/date.c builds and changes as php_date.c does.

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
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

unsafe extern "C" {
    fn sharp_date_zone_new(name: *const c_char) -> *mut c_void;
    fn sharp_date_new(
        text: *const u8,
        length: usize,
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
    fn sharp_date_set_zone(time: *mut c_void, zone: *const c_void);
    fn sharp_date_zone_of(time: *const c_void) -> *mut c_void;
    fn sharp_date_clone(time: *const c_void) -> *mut c_void;
    fn sharp_date_free(time: *mut c_void);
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

/// A time of timelib's, which this alone holds.
struct Moment(*mut c_void);

impl Drop for Moment {
    fn drop(&mut self) {
        // SAFETY: timelib made it, and nothing else holds it.
        unsafe { sharp_date_free(self.0) };
    }
}

static TABLE: Table = Table::built_in::<Moment>();
static IMMUTABLE_TABLE: Table = Table::built_in::<Moment>();
static ZONE_TABLE: Table = Table::built_in::<Moment>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"DateTime",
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
        (b"setTimestamp", set_timestamp),
        (b"setTimezone", set_timezone),
    ],
    statics: &[],
};

pub(crate) static IMMUTABLE_CLASS: BuiltIn = BuiltIn {
    name: b"DateTimeImmutable",
    table: &IMMUTABLE_TABLE,
    make: construct_immutable,
    methods: CLASS.methods,
    statics: &[],
};

pub(crate) static ZONE_CLASS: BuiltIn = BuiltIn {
    name: b"DateTimeZone",
    table: &ZONE_TABLE,
    make: construct_zone,
    methods: &[(b"getName", get_name)],
    statics: &[],
};

/// What timelib reads of a time.
struct Read {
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

fn read(time: &Moment) -> Read {
    let (mut timestamp, mut microsecond, mut offset) = (0, 0, 0);
    let (mut summer, mut kind, mut buffer) = (0, 0, [0; 16]);
    let (mut abbreviation, mut name) = (std::ptr::null(), std::ptr::null());
    // SAFETY: the time is timelib's, and each place takes what its type says.
    unsafe {
        sharp_date_read(
            time.0,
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

    Read { timestamp, microsecond, offset, summer: summer != 0, abbreviation, name }
}

fn zone_object(zone: *mut c_void) -> Mixed {
    Mixed::Object(Reference::built_in(&ZONE_TABLE, Moment(zone)))
}

/// The zone a value holds, where it is a `DateTimeZone`.
fn zone_of(value: &Mixed) -> Option<&Moment> {
    let Mixed::Object(object) = value else {
        return None;
    };

    object.held_by::<Moment>(&ZONE_TABLE)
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

fn made(words: &[Words], table: &'static Table, class: &str) -> Words {
    let values = taken(words);
    let written = string(&values, 0);
    let zone = values.get(1).and_then(zone_of).map_or(std::ptr::null_mut(), |zone| zone.0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    let mut message = [0; 256];
    // SAFETY: the text holds its length, the zones are timelib's or null, and the message takes 256 bytes.
    let time = unsafe {
        sharp_date_new(
            written.as_ptr(),
            written.len(),
            seconds,
            i64::from(now.subsec_micros()),
            zone,
            date::default_tz(),
            &raw mut message,
        )
    };
    if time.is_null() {
        let message = format!("{class}::__construct(): {}", said(&message));

        return thrown(b"datemalformedstringexception", &message);
    }

    Words::new(Mixed::Object(Reference::built_in(table, Moment(time))))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    made(unsafe { passed(arguments, count) }, &TABLE, "DateTime")
}

unsafe extern "C" fn construct_immutable(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    made(unsafe { passed(arguments, count) }, &IMMUTABLE_TABLE, "DateTimeImmutable")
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
fn changed(words: &[Words], change: impl FnOnce(*mut c_void, &[Mixed]) -> bool) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of DateTime runs on its object");
    };
    let values: Vec<Mixed> = values.collect();
    if let Some(held) = object.held_by::<Moment>(&TABLE) {
        let done = change(held.0, &values);

        return Words::new(if done { Mixed::Object(object.clone()) } else { Mixed::Bool(false) });
    }
    let Some(held) = object.held_by::<Moment>(&IMMUTABLE_TABLE) else {
        panic!("a method of DateTime runs on its object");
    };
    // SAFETY: the time is timelib's.
    let copy = Moment(unsafe { sharp_date_clone(held.0) });
    if !change(copy.0, &values) {
        return Words::new(Mixed::Bool(false));
    }

    Words::new(Mixed::Object(Reference::built_in(&IMMUTABLE_TABLE, copy)))
}

unsafe extern "C" fn format(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let time = read(held);
        let at = (time.timestamp, time.microsecond);
        let zone = (time.offset, time.summer);

        text(&date::date_in(&string(values, 0), at, zone, time.abbreviation, time.name))
    })
}

unsafe extern "C" fn get_timestamp(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Int(read(held).timestamp)))
}

unsafe extern "C" fn get_microsecond(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Int(i64::from(read(held).microsecond))))
}

unsafe extern "C" fn get_offset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Int(read(held).offset)))
}

unsafe extern "C" fn get_timezone(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        // SAFETY: the time is timelib's.
        Words::new(zone_object(unsafe { sharp_date_zone_of(held.0) }))
    })
}

unsafe extern "C" fn modify(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values| {
        let written = string(values, 0);
        let mut message = [0; 256];
        // SAFETY: the time is timelib's, the text holds its length, and the message takes 256 bytes.
        let done = unsafe { sharp_date_modify(time, written.as_ptr(), written.len(), &raw mut message) };
        if done == 0 {
            let message = format!("DateTime::modify(): {}", said(&message));
            thrown(b"datemalformedstringexception", &message);
        }

        done != 0
    })
}

unsafe extern "C" fn set_date(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values| {
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_date(time, integer(values, 0), integer(values, 1), integer(values, 2)) };

        true
    })
}

unsafe extern "C" fn set_time(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values| {
        let [hour, minute, second, microsecond] = [0, 1, 2, 3].map(|at| integer(values, at));
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_time(time, hour, minute, second, microsecond) };

        true
    })
}

unsafe extern "C" fn set_timestamp(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values| {
        // SAFETY: the time is timelib's.
        unsafe { sharp_date_set_timestamp(time, integer(values, 0)) };

        true
    })
}

unsafe extern "C" fn set_timezone(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    changed(unsafe { passed(arguments, count) }, |time, values| {
        let Some(zone) = values.first().and_then(zone_of) else {
            return false;
        };
        // SAFETY: both are timelib's.
        unsafe { sharp_date_set_zone(time, zone.0) };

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
