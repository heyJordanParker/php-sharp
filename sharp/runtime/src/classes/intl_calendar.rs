//! ext/intl's `IntlCalendar` and `IntlGregorianCalendar`, each of which holds a calendar of ICU's.

use std::ffi::CString;
use std::ffi::c_void;

use super::intl;
use super::intl_time_zone;
use super::locale;
use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::icu;
use crate::icu::Icu;
use crate::icu::Opened;
use crate::icu::Status;
use crate::icu_dates;
use crate::mixed::Mixed;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Calendar(Opened);

static TABLE: Table = Table::built_in::<Calendar>();

pub(crate) static GREGORIAN_CLASS: BuiltIn = BuiltIn {
    name: b"IntlGregorianCalendar",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"get", get),
        (b"set", set),
        (b"setDateTime", set_date_time),
        (b"setTime", set_time),
        (b"getTime", get_time),
        (b"clear", clear),
        (b"setSkippedWallTimeOption", set_skipped_wall_time_option),
        (b"setRepeatedWallTimeOption", set_repeated_wall_time_option),
        (b"setFirstDayOfWeek", set_first_day_of_week),
        (b"setMinimalDaysInFirstWeek", set_minimal_days_in_first_week),
    ],
    statics: &[],
};

/// The calendar a value holds.
pub(super) fn calendar_of(value: &Mixed) -> Option<&Opened> {
    let Mixed::Object(object) = value else {
        return None;
    };

    object.held_by::<Calendar>(&TABLE).map(|calendar| &calendar.0)
}

/// The object of the calendar.
pub(super) fn calendar_object(calendar: Opened) -> Words {
    Words::new(Mixed::Object(Reference::built_in(&TABLE, Calendar(calendar))))
}

/// A Gregorian calendar of the zone, in the locale of the name or else the one the program runs in.
pub(super) fn opened(icu: &Icu, zone: &[u16], named: Option<Vec<u8>>) -> Result<Opened, Status> {
    let named = named.filter(|named| !named.is_empty()).unwrap_or_else(locale::default_locale);
    // A name with a NUL is no locale, so it is read up to there, as ICU reads it.
    let named: Vec<u8> = named.into_iter().take_while(|&byte| byte != 0).collect();

    icu.calendar(zone, &CString::new(named).unwrap_or_default())
}

/// The ID of the zone an argument names, or of the zone the program runs in where it names none.
pub(super) fn zone_argument(icu: &Icu, zone: Option<&Mixed>) -> Vec<u16> {
    if let Some(id) = zone.and_then(intl_time_zone::id_of) {
        return id.to_vec();
    }
    let name = match zone {
        Some(object @ Mixed::Object(_)) => super::date_time::zone_name(object),
        other => intl::string(other).filter(|name| !name.is_empty()),
    };

    intl_time_zone::id_named(icu, &name.unwrap_or_else(|| crate::date::default_zone().to_vec()))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let icu = match intl::linked() {
        Ok(icu) => icu,
        Err(thrown) => return thrown,
    };
    if values.len() > 2 {
        return intl::thrown(b"error", "IntlGregorianCalendar takes a time zone and a locale");
    }
    let zone = zone_argument(icu, values.first());

    opened(icu, &zone, intl::string(values.get(1))).map_or_else(
        |status| {
            let message = format!("IntlGregorianCalendar::__construct(): {}", icu.error_name(status));
            icu::set_error(status, Some(message.clone()));

            intl::thrown(b"intlexception", &message)
        },
        calendar_object,
    )
}

/// Runs `answer` on the calendar a method is called on, and on the arguments after it.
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
    let (Some(calendar), Some(rest)) = (values.first().and_then(calendar_of), values.get(1..)) else {
        panic!("a method of IntlGregorianCalendar runs on its object");
    };
    match intl::linked() {
        Ok(icu) => answer(icu, calendar, rest),
        Err(thrown) => thrown,
    }
}

/// The integer of the argument, which is 0 where the call leaves it out.
fn number(values: &[Mixed], at: usize) -> i32 {
    let value = values.get(at).map_or(0, crate::compiled::int);

    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// The field the first argument names, or PHP's `ValueError` for a number no field has.
fn field(method: &str, values: &[Mixed]) -> Result<i32, Words> {
    let field = number(values, 0);
    if (0..icu_dates::FIELDS).contains(&field) {
        return Ok(field);
    }
    let message = format!("IntlCalendar::{method}(): Argument #1 ($field) must be a valid calendar field");

    Err(intl::thrown(b"valueerror", &message))
}

unsafe extern "C" fn get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, values| {
            let field = match field("get", values) {
                Ok(field) => field,
                Err(thrown) => return thrown,
            };
            icu.field(calendar, field).map_or_else(
                |status| intl::failed(icu, "IntlCalendar::get", status),
                |value| Words::new(Mixed::Int(value.into())),
            )
        })
    }
}

unsafe extern "C" fn set(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, values| {
            if values.len() != 2 {
                return intl::thrown(b"error", "IntlCalendar::set() takes a field and its value");
            }
            let field = match field("set", values) {
                Ok(field) => field,
                Err(thrown) => return thrown,
            };
            icu.set_field(calendar, field, number(values, 1));

            Words::new(Mixed::Bool(true))
        })
    }
}

unsafe extern "C" fn set_date_time(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, values| {
            let parts = std::array::from_fn(|at| number(values, at));

            intl::done(icu, "IntlCalendar::setDateTime", icu.set_date_time(calendar, parts))
        })
    }
}

/// A number of milliseconds, as `setTime` takes it.
fn millis(value: Option<&Mixed>) -> f64 {
    match value {
        Some(Mixed::Float(millis)) => *millis,
        Some(other) => crate::compiled::int(other) as f64,
        None => 0.0,
    }
}

unsafe extern "C" fn set_time(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, values| {
            intl::done(icu, "IntlCalendar::setTime", icu.set_millis(calendar, millis(values.first())))
        })
    }
}

unsafe extern "C" fn get_time(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, _| {
            icu.millis(calendar).map_or_else(
                |status| intl::failed(icu, "IntlCalendar::getTime", status),
                |millis| Words::new(Mixed::Float(millis)),
            )
        })
    }
}

unsafe extern "C" fn clear(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, values| {
            let one = match values.first() {
                None | Some(Mixed::Null) => None,
                Some(_) => match field("clear", values) {
                    Ok(field) => Some(field),
                    Err(thrown) => return thrown,
                },
            };
            icu.clear(calendar, one);

            Words::new(Mixed::Bool(true))
        })
    }
}

/// Sets the attribute to the first argument.
///
/// # Safety
///
/// As a method's call.
unsafe fn attribute(arguments: *const Words, count: usize, attribute: i32) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, calendar, values| {
            icu.set_calendar_attribute(calendar, attribute, number(values, 0));

            Words::new(Mixed::Bool(true))
        })
    }
}

unsafe extern "C" fn set_skipped_wall_time_option(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { attribute(arguments, count, icu_dates::SKIPPED_WALL_TIME) }
}

unsafe extern "C" fn set_repeated_wall_time_option(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { attribute(arguments, count, icu_dates::REPEATED_WALL_TIME) }
}

unsafe extern "C" fn set_first_day_of_week(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { attribute(arguments, count, icu_dates::FIRST_DAY_OF_WEEK) }
}

unsafe extern "C" fn set_minimal_days_in_first_week(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { attribute(arguments, count, icu_dates::MINIMAL_DAYS_IN_FIRST_WEEK) }
}
