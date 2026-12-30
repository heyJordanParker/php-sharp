//! ext/intl's `IntlTimeZone`, which holds the ID of one of ICU's time zones.

use std::ffi::c_void;

use super::intl;
use super::reflection_class::passed;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::icu::Icu;
use crate::mixed::Mixed;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

/// The zone's ID, in UTF-16.
struct Zone(Vec<u16>);

static TABLE: Table = Table::built_in::<Zone>();

/// The ID `createTimeZone` gives a zone ICU does not know.
const UNKNOWN: &str = "Etc/Unknown";

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"IntlTimeZone",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"getID", get_id),
        (b"getOffset", get_offset),
        (b"getRawOffset", get_raw_offset),
        (b"useDaylightTime", use_daylight_time),
    ],
    statics: &[
        (b"createTimeZone", create_time_zone),
        (b"countEquivalentIDs", count_equivalent_ids),
        (b"getEquivalentID", get_equivalent_id),
        (b"getIanaID", get_iana_id),
    ],
};

/// The ID of the zone a value holds.
pub(super) fn id_of(value: &Mixed) -> Option<&[u16]> {
    let Mixed::Object(object) = value else {
        return None;
    };

    object.held_by::<Zone>(&TABLE).map(|zone| zone.0.as_slice())
}

/// The ID of the zone of a name, which is `Etc/Unknown` for a name ICU does not know.
pub(super) fn id_named(icu: &Icu, name: &[u8]) -> Vec<u16> {
    let found = icu.utf16(name).ok().and_then(|name| icu.zone_id(&name));

    found.unwrap_or_else(|| UNKNOWN.encode_utf16().collect())
}

/// The object of the zone.
fn zone_object(id: Vec<u16>) -> Words {
    Words::new(Mixed::Object(Reference::built_in(&TABLE, Zone(id))))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));

    intl::thrown(b"error", "Call to private IntlTimeZone::__construct() from global scope")
}

unsafe extern "C" fn create_time_zone(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let icu = match intl::linked() {
        Ok(icu) => icu,
        Err(thrown) => return thrown,
    };

    zone_object(id_named(icu, &intl::string(values.first()).unwrap_or_default()))
}

/// Runs `answer` on the zone a method of the class is called on, and on the arguments after it.
///
/// # Safety
///
/// As a method's call.
unsafe fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Icu, &[u16], &[Mixed]) -> Words) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let (Some(zone), Some(rest)) = (values.first().and_then(id_of), values.get(1..)) else {
        panic!("a method of IntlTimeZone runs on its object");
    };
    match intl::linked() {
        Ok(icu) => answer(icu, zone, rest),
        Err(thrown) => thrown,
    }
}

unsafe extern "C" fn get_id(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, zone, _| {
            icu.utf8(zone).map_or_else(|status| intl::failed(icu, "IntlTimeZone::getID", status), |id| text(&id))
        })
    }
}

unsafe extern "C" fn get_raw_offset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, zone, _| {
            icu.zone_offsets(zone, 0.0, false).map_or_else(
                |status| intl::failed(icu, "IntlTimeZone::getRawOffset", status),
                |(raw, _)| Words::new(Mixed::Int(raw.into())),
            )
        })
    }
}

/// `getOffset`, whose offsets `sharp_zone_offsets` writes where the call's by-reference arguments are.
unsafe extern "C" fn get_offset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |_, _, _| {
            intl::thrown(b"error", "IntlTimeZone::getOffset() takes its offsets by reference in a call by name alone")
        })
    }
}

unsafe extern "C" fn use_daylight_time(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe {
        method(arguments, count, |icu, zone, _| {
            icu.saves_daylight(zone).map_or_else(
                |status| intl::failed(icu, "IntlTimeZone::useDaylightTime", status),
                |saves| Words::new(Mixed::Bool(saves)),
            )
        })
    }
}

/// Runs `answer` on the zones that are another name of the one a static method names first.
///
/// # Safety
///
/// As a call by name.
unsafe fn equivalents(arguments: *const Words, count: usize, answer: impl FnOnce(Vec<Vec<u8>>, &[Mixed]) -> Words) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let icu = match intl::linked() {
        Ok(icu) => icu,
        Err(thrown) => return thrown,
    };
    let name = intl::string(values.first()).unwrap_or_default();
    let found = icu.utf16(&name).and_then(|name| icu.equivalent_zones(&name));

    found.map_or_else(
        |status| intl::failed(icu, "IntlTimeZone::countEquivalentIDs", status),
        |found| answer(found, values.get(1..).unwrap_or_default()),
    )
}

unsafe extern "C" fn count_equivalent_ids(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe {
        equivalents(arguments, count, |found, _| {
            Words::new(Mixed::Int(i64::try_from(found.len()).unwrap_or(i64::MAX)))
        })
    }
}

unsafe extern "C" fn get_equivalent_id(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe {
        equivalents(arguments, count, |found, rest| {
            let at = rest.first().map_or(0, crate::compiled::int);
            let id = usize::try_from(at).ok().and_then(|at| found.get(at));

            id.map_or_else(|| text(b""), |id| Words::new(Mixed::String(Text::new(id.clone()))))
        })
    }
}

unsafe extern "C" fn get_iana_id(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let icu = match intl::linked() {
        Ok(icu) => icu,
        Err(thrown) => return thrown,
    };
    let name = intl::string(values.first()).unwrap_or_default();
    let found = icu.utf16(&name).ok().and_then(|name| icu.iana_zone_id(&name));
    let found = found.and_then(|id| icu.utf8(&id).ok());

    found.map_or_else(|| Words::new(Mixed::Bool(false)), |id| text(&id))
}

/// `$zone->getOffset($date, $local, $rawOffset, $dstOffset)` on a value of any type: what it returns, then what the
/// last two arguments hold after it. An object of another class is called by name with the four values, none of which
/// it can write.
///
/// # Safety
///
/// Each argument is a value the caller holds through the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_zone_offsets(
    object: *const Words,
    date: *const Words,
    local: *const Words,
    raw: *const Words,
    saving: *const Words,
) -> Words {
    // SAFETY: the caller's contract above.
    let [object, date, local, raw, saving] =
        [object, date, local, raw, saving].map(|words| unsafe { (*words).lent() }.clone());
    let result = |values: [Mixed; 3]| Words::new(Mixed::Array(crate::mixed::Array::list(values)));
    let Some(zone) = id_of(&object) else {
        let arguments: Vec<Words> =
            [object, date, local, raw.clone(), saving.clone()].into_iter().map(Words::new).collect();
        let answer = crate::names::call_method(b"getOffset", &arguments, b"");
        // SAFETY: a call gives one holder of its result.
        let answer = unsafe { answer.take() };

        return result([answer, raw, saving]);
    };
    let icu = match intl::linked() {
        Ok(icu) => icu,
        Err(thrown) => return thrown,
    };
    let date = match date {
        Mixed::Float(date) => date,
        other => crate::compiled::int(&other) as f64,
    };

    match icu.zone_offsets(zone, date, local.to_bool()) {
        Ok((raw, saving)) => result([Mixed::Bool(true), Mixed::Int(raw.into()), Mixed::Int(saving.into())]),
        Err(status) => {
            // SAFETY: `failed` gives one holder of its `false`.
            let answer = unsafe { intl::failed(icu, "IntlTimeZone::getOffset", status).take() };

            result([answer, raw, saving])
        }
    }
}
