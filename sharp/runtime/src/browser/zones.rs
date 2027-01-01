//! What `Sharp.Time.TimeZone` asks of a zone, which the browser's own time zone database answers.

use std::mem::ManuallyDrop;

use super::tasks;
use crate::value::List;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// The seconds the zone is ahead of UTC at the time, or NaN for a name of none.
    safe fn zone_offset(name: *const u8, length: usize, seconds: f64) -> f64;
    /// Writes the names the browser lists, one to a line.
    safe fn zone_names() -> usize;
}

type Taken = ManuallyDrop<Text>;

fn offset(name: &[u8], seconds: i64) -> Option<i64> {
    let offset = zone_offset(name.as_ptr(), name.len(), seconds as f64);

    (!offset.is_nan()).then_some(offset as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_zone_names(_: bool) -> List<Text> {
    zone_names();

    List::new(tasks::reserved().split(|byte| *byte == b'\n').map(Text::copied).collect())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_zone_offset(name: Taken, timestamp: i64) -> i64 {
    offset(&name, timestamp).unwrap_or_default()
}

/// Whether the zone was ahead of UTC by another time in some half year since 1900.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_zone_changes(name: Taken) -> bool {
    const HALF_YEAR: i64 = 182 * 86_400;
    let first = offset(&name, 0);

    (-140..=140).any(|half| offset(&name, half * HALF_YEAR) != first)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_zone_has_rules(name: Taken) -> bool {
    sharp_zone_is_known(name)
}

/// The three names are of abbreviations with no rules.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_zone_is_known(name: Taken) -> bool {
    !matches!(&name[..], b"EST" | b"MST" | b"HST")
        && name.first().is_some_and(u8::is_ascii_uppercase)
        && offset(&name, 0).is_some()
}
