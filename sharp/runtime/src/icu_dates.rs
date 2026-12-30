//! ICU's calendars, time zones and date formatters, as `ext/intl` uses them.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_void;
use std::ptr;

use crate::icu::BUFFER_OVERFLOW_ERROR;
use crate::icu::Icu;
use crate::icu::Opened;
use crate::icu::Status;
use crate::icu::ZERO_ERROR;

/// `UCAL_GREGORIAN`.
const GREGORIAN: i32 = 1;

/// The calendar's fields, by ICU's numbers, which are PHP's.
pub(crate) const EXTENDED_YEAR: i32 = 19;
pub(crate) const FIELDS: i32 = 23;
const YEAR: i32 = 1;
const MONTH: i32 = 2;
const DAY_OF_MONTH: i32 = 5;
const HOUR_OF_DAY: i32 = 11;
const MINUTE: i32 = 12;
const SECOND: i32 = 13;
const MILLISECOND: i32 = 14;
const ZONE_OFFSET: i32 = 15;
const DST_OFFSET: i32 = 16;

/// The calendar's attributes, by ICU's numbers.
pub(crate) const FIRST_DAY_OF_WEEK: i32 = 1;
pub(crate) const MINIMAL_DAYS_IN_FIRST_WEEK: i32 = 2;
pub(crate) const REPEATED_WALL_TIME: i32 = 3;
pub(crate) const SKIPPED_WALL_TIME: i32 = 4;

/// `UCAL_TZ_LOCAL_FORMER` and `UCAL_TZ_LOCAL_LATTER`, which `TimeZone::getOffset` takes a skipped and a repeated
/// local time by.
const FORMER: i32 = 0x04;
const LATTER: i32 = 0x0C;

/// The functions of a calendar and of a date formatter, in the order intl/icu.c lists them.
#[repr(C)]
pub struct Dates {
    open_calendar: unsafe extern "C" fn(*const u16, i32, *const c_char, i32, *mut Status) -> *mut c_void,
    close_calendar: unsafe extern "C" fn(*mut c_void),
    clone_calendar: unsafe extern "C" fn(*const c_void, *mut Status) -> *mut c_void,
    get: unsafe extern "C" fn(*const c_void, i32, *mut Status) -> i32,
    set: unsafe extern "C" fn(*mut c_void, i32, i32),
    set_date_time: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, i32, i32, *mut Status),
    set_millis: unsafe extern "C" fn(*mut c_void, f64, *mut Status),
    millis: unsafe extern "C" fn(*const c_void, *mut Status) -> f64,
    clear: unsafe extern "C" fn(*mut c_void),
    clear_field: unsafe extern "C" fn(*mut c_void, i32),
    set_attribute: unsafe extern "C" fn(*mut c_void, i32, i32),
    canonical_zone: unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut i8, *mut Status) -> i32,
    iana_zone: unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut Status) -> i32,
    offset_from_local: unsafe extern "C" fn(*const c_void, i32, i32, *mut i32, *mut i32, *mut Status),
    open_zones: unsafe extern "C" fn(*mut Status) -> *mut c_void,
    next_name: unsafe extern "C" fn(*mut c_void, *mut i32, *mut Status) -> *const c_char,
    close_names: unsafe extern "C" fn(*mut c_void),
    open_format:
        unsafe extern "C" fn(i32, i32, *const c_char, *const u16, i32, *const u16, i32, *mut Status) -> *mut c_void,
    close_format: unsafe extern "C" fn(*mut c_void),
    apply_pattern: unsafe extern "C" fn(*mut c_void, i8, *const u16, i32),
    format: unsafe extern "C" fn(*const c_void, f64, *mut u16, i32, *mut c_void, *mut Status) -> i32,
    parse: unsafe extern "C" fn(*const c_void, *mut c_void, *const u16, i32, *mut i32, *mut Status),
    format_calendar: unsafe extern "C" fn(*const c_void) -> *const c_void,
    set_format_calendar: unsafe extern "C" fn(*mut c_void, *const c_void),
}

/// The length of a text as ICU takes it.
fn length(units: &[u16]) -> Result<i32, Status> {
    i32::try_from(units.len()).map_err(|_| BUFFER_OVERFLOW_ERROR)
}

/// What a function that writes units into a place gives, with a longer place where the first is too short.
fn written(mut write: impl FnMut(*mut u16, i32, &mut Status) -> i32) -> Result<Vec<u16>, Status> {
    let mut room = 64;
    loop {
        let mut units = vec![0; usize::try_from(room).unwrap_or_default()];
        let mut status = ZERO_ERROR;
        let needed = write(units.as_mut_ptr(), room, &mut status);
        if needed > room {
            room = needed;
            continue;
        }
        if status > ZERO_ERROR {
            return Err(status);
        }
        units.truncate(usize::try_from(needed).unwrap_or_default());

        return Ok(units);
    }
}

fn checked<T>(value: T, status: Status) -> Result<T, Status> {
    if status > ZERO_ERROR { Err(status) } else { Ok(value) }
}

impl Icu {
    /// The ID a time zone of the name has: the name itself for a zone ICU lists, the normalized form of a custom
    /// offset such as `GMT+0530`, and none for any other name.
    pub(crate) fn zone_id(&self, name: &[u16]) -> Option<Vec<u16>> {
        let given = length(name).ok()?;
        let mut listed = 0;
        let canonical = written(|into, room, status| {
            // SAFETY: the places hold the lengths given.
            unsafe { (self.dates.canonical_zone)(name.as_ptr(), given, into, room, &raw mut listed, status) }
        })
        .ok()?;

        Some(if listed == 0 { canonical } else { name.to_vec() })
    }

    /// The zone's canonical ID, or none for a name ICU does not know.
    pub(crate) fn canonical_zone_id(&self, name: &[u16]) -> Option<Vec<u16>> {
        let given = length(name).ok()?;
        let mut listed = 0;

        written(|into, room, status| {
            // SAFETY: the places hold the lengths given.
            unsafe { (self.dates.canonical_zone)(name.as_ptr(), given, into, room, &raw mut listed, status) }
        })
        .ok()
    }

    /// The IANA ID of the zone.
    pub(crate) fn iana_zone_id(&self, name: &[u16]) -> Option<Vec<u16>> {
        let given = length(name).ok()?;

        written(|into, room, status| {
            // SAFETY: the places hold the lengths given.
            unsafe { (self.dates.iana_zone)(name.as_ptr(), given, into, room, status) }
        })
        .ok()
    }

    /// The IDs of the zones ICU lists that are another name of the zone, itself among them.
    pub(crate) fn equivalent_zones(&self, name: &[u16]) -> Result<Vec<Vec<u8>>, Status> {
        let Some(canonical) = self.canonical_zone_id(name) else {
            return Ok(Vec::new());
        };
        let mut status = ZERO_ERROR;
        // SAFETY: the status is a place for one.
        let names = unsafe { (self.dates.open_zones)(&raw mut status) };
        let names = Opened::new(names, status, self.dates.close_names)?;
        let mut found = Vec::new();
        loop {
            let mut size = 0;
            // SAFETY: the names are open, and the places are places for what they are given.
            let next = unsafe { (self.dates.next_name)(names.pointer, &raw mut size, &raw mut status) };
            if status > ZERO_ERROR || next.is_null() {
                return checked(found, status);
            }
            // SAFETY: the name ends in a NUL, and lasts until the next is read.
            let next = unsafe { CStr::from_ptr(next) }.to_bytes();
            let units: Vec<u16> = next.iter().map(|&byte| byte.into()).collect();
            if self.canonical_zone_id(&units).as_ref() == Some(&canonical) {
                found.push(next.to_vec());
            }
        }
    }

    /// A Gregorian calendar of the zone and the locale, at the time it is made.
    pub(crate) fn calendar(&self, zone: &[u16], locale: &CStr) -> Result<Opened, Status> {
        let size = length(zone)?;
        let mut status = ZERO_ERROR;
        // SAFETY: the zone holds its length, and the locale ends in a NUL.
        let calendar =
            unsafe { (self.dates.open_calendar)(zone.as_ptr(), size, locale.as_ptr(), GREGORIAN, &raw mut status) };

        Opened::new(calendar, status, self.dates.close_calendar)
    }

    pub(crate) fn calendar_copy(&self, calendar: *const c_void) -> Result<Opened, Status> {
        let mut status = ZERO_ERROR;
        // SAFETY: the calendar is ICU's, and open.
        let copy = unsafe { (self.dates.clone_calendar)(calendar, &raw mut status) };

        Opened::new(copy, status, self.dates.close_calendar)
    }

    pub(crate) fn field(&self, calendar: &Opened, field: i32) -> Result<i32, Status> {
        let mut status = ZERO_ERROR;
        // SAFETY: the calendar is open, and its caller gives a field below `FIELDS`.
        let value = unsafe { (self.dates.get)(calendar.pointer, field, &raw mut status) };

        checked(value, status)
    }

    pub(crate) fn set_field(&self, calendar: &Opened, field: i32, value: i32) {
        // SAFETY: the calendar is open, and its caller gives a field below `FIELDS`.
        unsafe { (self.dates.set)(calendar.pointer, field, value) };
    }

    /// Sets the year, the month counted from 0, the day, and the time of day.
    pub(crate) fn set_date_time(&self, calendar: &Opened, parts: [i32; 6]) -> Result<(), Status> {
        let [year, month, day, hour, minute, second] = parts;
        let mut status = ZERO_ERROR;
        // SAFETY: the calendar is open.
        unsafe {
            (self.dates.set_date_time)(calendar.pointer, year, month, day, hour, minute, second, &raw mut status);
        }

        checked((), status)
    }

    pub(crate) fn set_millis(&self, calendar: &Opened, millis: f64) -> Result<(), Status> {
        let mut status = ZERO_ERROR;
        // SAFETY: the calendar is open.
        unsafe { (self.dates.set_millis)(calendar.pointer, millis, &raw mut status) };

        checked((), status)
    }

    pub(crate) fn millis(&self, calendar: &Opened) -> Result<f64, Status> {
        let mut status = ZERO_ERROR;
        // SAFETY: the calendar is open.
        let millis = unsafe { (self.dates.millis)(calendar.pointer, &raw mut status) };

        checked(millis, status)
    }

    /// Clears every field, or the one.
    pub(crate) fn clear(&self, calendar: &Opened, field: Option<i32>) {
        match field {
            // SAFETY: the calendar is open, and its caller gives a field below `FIELDS`.
            Some(field) => unsafe { (self.dates.clear_field)(calendar.pointer, field) },
            // SAFETY: the calendar is open.
            None => unsafe { (self.dates.clear)(calendar.pointer) },
        }
    }

    pub(crate) fn set_calendar_attribute(&self, calendar: &Opened, attribute: i32, value: i32) {
        // SAFETY: the calendar is open, and ICU takes any value of an attribute.
        unsafe { (self.dates.set_attribute)(calendar.pointer, attribute, value) };
    }

    /// The raw offset and the daylight saving offset, in milliseconds, of the zone at the instant, or at the local
    /// time the number says where `local`.
    pub(crate) fn zone_offsets(&self, zone: &[u16], date: f64, local: bool) -> Result<(i32, i32), Status> {
        let utc: Vec<u16> = "UTC".encode_utf16().collect();
        let at = self.calendar(&utc, c"en_US_POSIX")?;
        self.set_millis(&at, date)?;
        let calendar = self.calendar(zone, c"en_US_POSIX")?;
        if !local {
            self.set_millis(&calendar, date)?;

            return Ok((self.field(&calendar, ZONE_OFFSET)?, self.field(&calendar, DST_OFFSET)?));
        }
        self.clear(&calendar, None);
        for field in [EXTENDED_YEAR, MONTH, DAY_OF_MONTH, HOUR_OF_DAY, MINUTE, SECOND, MILLISECOND] {
            self.set_field(&calendar, field, self.field(&at, field)?);
        }
        let (mut raw, mut saving) = (0, 0);
        let mut status = ZERO_ERROR;
        // SAFETY: the calendar is open, and the places are places for what they are given.
        unsafe {
            (self.dates.offset_from_local)(
                calendar.pointer,
                FORMER,
                LATTER,
                &raw mut raw,
                &raw mut saving,
                &raw mut status,
            );
        }

        checked((raw, saving), status)
    }

    /// Whether the zone saves daylight at some time of the year it is now.
    pub(crate) fn saves_daylight(&self, zone: &[u16]) -> Result<bool, Status> {
        let calendar = self.calendar(zone, c"en_US_POSIX")?;
        let year = self.field(&calendar, YEAR)?;
        for month in 0..12 {
            self.set_date_time(&calendar, [year, month, 1, 0, 0, 0])?;
            if self.field(&calendar, DST_OFFSET)? != 0 {
                return Ok(true);
            }
        }

        Ok(false)
    }

    /// A date formatter of the styles and the locale, with the pattern where one is given.
    pub(crate) fn formatter(
        &self,
        date_style: i32,
        time_style: i32,
        locale: &CStr,
        pattern: Option<&[u16]>,
    ) -> Result<Opened, Status> {
        let (units, size) = match pattern {
            Some(pattern) => (pattern.as_ptr(), length(pattern)?),
            None => (ptr::null(), 0),
        };
        let mut status = ZERO_ERROR;
        // SAFETY: the pattern holds its length, and the locale ends in a NUL.
        let formatter = unsafe {
            (self.dates.open_format)(
                time_style,
                date_style,
                locale.as_ptr(),
                ptr::null(),
                0,
                units,
                size,
                &raw mut status,
            )
        };
        let formatter = Opened::new(formatter, status, self.dates.close_format)?;
        if pattern.is_some() {
            // SAFETY: the formatter is open, and the pattern holds its length. PHP gives it as a localized one.
            unsafe { (self.dates.apply_pattern)(formatter.pointer, 1, units, size) };
        }

        Ok(formatter)
    }

    /// The instant as the formatter writes it.
    pub(crate) fn formatted(&self, formatter: &Opened, millis: f64) -> Result<Vec<u16>, Status> {
        written(|into, room, status| {
            // SAFETY: the formatter is open, and the place holds the room given.
            unsafe { (self.dates.format)(formatter.pointer, millis, into, room, ptr::null_mut(), status) }
        })
    }

    /// Reads the text into the formatter's own calendar, and gives the instant it says.
    pub(crate) fn parsed(&self, formatter: &Opened, text: &[u16]) -> Result<f64, Status> {
        let size = length(text)?;
        let calendar = self.formatter_calendar(formatter).cast_mut();
        let mut status = ZERO_ERROR;
        // SAFETY: both are open, and the text holds its length.
        unsafe {
            (self.dates.parse)(formatter.pointer, calendar, text.as_ptr(), size, ptr::null_mut(), &raw mut status);
        }
        checked((), status)?;
        // SAFETY: the calendar is the formatter's, and open.
        let millis = unsafe { (self.dates.millis)(calendar, &raw mut status) };

        checked(millis, status)
    }

    /// The formatter's calendar, which it keeps.
    pub(crate) fn formatter_calendar(&self, formatter: &Opened) -> *const c_void {
        // SAFETY: the formatter is open.
        unsafe { (self.dates.format_calendar)(formatter.pointer) }
    }

    /// Has the formatter keep a copy of the calendar in place of its own.
    pub(crate) fn set_formatter_calendar(&self, formatter: &Opened, calendar: &Opened) {
        // SAFETY: both are open.
        unsafe { (self.dates.set_format_calendar)(formatter.pointer, calendar.pointer) };
    }
}
