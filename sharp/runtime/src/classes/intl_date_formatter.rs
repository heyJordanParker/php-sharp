//! ext/intl's `IntlDateFormatter`, which holds a date formatter of ICU's.

#![expect(clippy::float_arithmetic, reason = "ICU counts an instant in a `double` of milliseconds")]

use std::ffi::CString;
use std::ffi::c_void;

use super::intl;
use super::intl_calendar;
use super::locale;
use super::reflection_class::passed;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::icu;
use crate::icu::Icu;
use crate::icu::Opened;
use crate::icu::Status;
use crate::mixed::Mixed;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Formatter(Opened);

static TABLE: Table = Table::built_in::<Formatter>();

/// `IntlDateFormatter::FULL`, the styles' value where a call leaves them out, and `PATTERN`.
const FULL: i64 = 0;
const PATTERN: i64 = -2;

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"IntlDateFormatter",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"format", format),
        (b"parseToCalendar", parse_to_calendar),
        (b"getCalendarObject", get_calendar_object),
        (b"setCalendar", set_calendar),
    ],
    statics: &[],
};

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let icu = match intl::linked() {
        Ok(icu) => icu,
        Err(thrown) => return thrown,
    };
    match made(icu, &values) {
        Ok(formatter) => Words::new(Mixed::Object(Reference::built_in(&TABLE, Formatter(formatter)))),
        Err(status) => {
            let message = format!("IntlDateFormatter::__construct(): {}", icu.error_name(status));
            icu::set_error(status, Some(message.clone()));

            intl::thrown(b"intlexception", &message)
        }
    }
}

/// The formatter of a constructor's arguments: the locale, the styles of the date and the time, the zone, the
/// calendar and the pattern.
fn made(icu: &Icu, values: &[Mixed]) -> Result<Opened, Status> {
    let style = |at: usize| values.get(at).map_or(FULL, crate::compiled::int);
    let (date, time) = (style(1), style(2));
    let allowed = |style: i64| matches!(style, PATTERN | -1..=3 | 128..=131);
    // `U_ILLEGAL_ARGUMENT_ERROR`.
    if !allowed(date) || !allowed(time) || (date == PATTERN && time != PATTERN) {
        return Err(1);
    }
    let named = intl::string(values.first()).filter(|named| !named.is_empty()).unwrap_or_else(locale::default_locale);
    let named: Vec<u8> = named.into_iter().take_while(|&byte| byte != 0).collect();
    let locale = CString::new(named.clone()).unwrap_or_default();
    let pattern = intl::string(values.get(5)).filter(|pattern| !pattern.is_empty());
    let pattern = pattern.map(|pattern| icu.utf16(&pattern)).transpose()?;
    let style = |style: i64| i32::try_from(style).unwrap_or_default();
    let formatter = icu.formatter(style(date), style(time), &locale, pattern.as_deref())?;
    // The formatter takes its zone from its calendar.
    let calendar = match values.get(4).and_then(intl_calendar::calendar_of) {
        Some(calendar) if matches!(values.get(3), None | Some(Mixed::Null)) => {
            icu.set_formatter_calendar(&formatter, calendar);

            return Ok(formatter);
        }
        _ => intl_calendar::opened(icu, &intl_calendar::zone_argument(icu, values.get(3)), Some(named))?,
    };
    icu.set_formatter_calendar(&formatter, &calendar);

    Ok(formatter)
}

/// Runs `answer` on the formatter a method is called on, and on the arguments after it.
///
/// # Safety
///
/// As a method's call.
unsafe fn method(
    arguments: *const Words,
    count: usize,
    answer: impl FnOnce(&Icu, &Opened, &[Mixed]) -> Words,
) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let formatter = match values.first() {
        Some(Mixed::Object(object)) => object.held_by::<Formatter>(&TABLE),
        _ => None,
    };
    let (Some(formatter), Some(rest)) = (formatter, values.get(1..)) else {
        panic!("a method of IntlDateFormatter runs on its object");
    };
    match intl::linked() {
        Ok(icu) => answer(icu, &formatter.0, rest),
        Err(thrown) => thrown,
    }
}

/// The instant, in milliseconds, that a value `format` takes says: a number of seconds, a calendar or a date.
fn instant(icu: &Icu, value: Option<&Mixed>) -> Option<f64> {
    match value? {
        Mixed::Int(seconds) => Some(*seconds as f64 * 1000.0),
        Mixed::Float(seconds) => Some(seconds * 1000.0),
        object @ Mixed::Object(_) => match intl_calendar::calendar_of(object) {
            Some(calendar) => icu.millis(calendar).ok(),
            None => super::date_time::millis(object),
        },
        _ => None,
    }
}

unsafe extern "C" fn format(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, formatter, values| {
            // `U_ILLEGAL_ARGUMENT_ERROR`.
            let Some(millis) = instant(icu, values.first()) else {
                return intl::failed(icu, "IntlDateFormatter::format", 1);
            };
            icu.formatted(formatter, millis).and_then(|units| icu.utf8(&units)).map_or_else(
                |status| intl::failed(icu, "IntlDateFormatter::format", status),
                |formatted| text(&formatted),
            )
        })
    }
}

/// An instant as PHP gives it: whole seconds as an `int`, and any other as a `float`.
fn seconds(millis: f64) -> Mixed {
    let seconds = millis / 1000.0;

    if seconds.fract() == 0.0 { Mixed::Int(seconds as i64) } else { Mixed::Float(seconds) }
}

unsafe extern "C" fn parse_to_calendar(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, formatter, values| {
            let read = intl::string(values.first()).unwrap_or_default();

            icu.utf16(&read).and_then(|units| icu.parsed(formatter, &units)).map_or_else(
                |status| intl::failed(icu, "IntlDateFormatter::parseToCalendar", status),
                |millis| Words::new(seconds(millis)),
            )
        })
    }
}

unsafe extern "C" fn get_calendar_object(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, formatter, _| {
            icu.calendar_copy(icu.formatter_calendar(formatter)).map_or_else(
                |status| intl::failed(icu, "IntlDateFormatter::getCalendarObject", status),
                intl_calendar::calendar_object,
            )
        })
    }
}

unsafe extern "C" fn set_calendar(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, formatter, values| {
            let Some(calendar) = values.first().and_then(intl_calendar::calendar_of) else {
                return intl::thrown(b"error", "IntlDateFormatter::setCalendar() takes a calendar");
            };
            icu.set_formatter_calendar(formatter, calendar);

            Words::new(Mixed::Bool(true))
        })
    }
}
