//! ext/intl's `idn_to_ascii` and `idn_to_utf8`, on the linked ICU.

use crate::icu::Icu;
use crate::icu::IdnaInfo;
use crate::icu::Opened;
use crate::icu::Status;
use crate::icu::ZERO_ERROR;

/// What a domain converts to.
#[derive(Debug)]
pub struct Converted {
    pub result: Vec<u8>,
    pub transitional_differs: bool,
    pub errors: u32,
    pub status: Status,
}

/// Why a domain converts to nothing.
#[derive(Debug)]
pub enum Failed {
    /// ICU refused, with what PHP says of it.
    Icu(Status, &'static str),
    /// The result is longer than a domain.
    TooLong,
}

/// The domain in ASCII, or back in UTF-8, by UTS #46 with the options of `IDNA_*`.
///
/// # Errors
///
/// Fails where ICU refuses, and for a result longer than a domain.
pub fn converted(icu: &Icu, domain: &[u8], options: i64, ascii: bool) -> Result<Converted, Failed> {
    let mut status = ZERO_ERROR;
    // SAFETY: the function takes any options.
    let idna = unsafe { (icu.open_idna)(options as u32, &raw mut status) };
    let idna = Opened::new(idna, status, icu.close_idna)
        .map_err(|status| Failed::Icu(status, "failed to open UIDNA instance"))?;
    let (function, room) = if ascii { (icu.to_ascii, 255) } else { (icu.to_unicode, 252 * 4) };
    let mut result = vec![0; room];
    let mut info = IdnaInfo { size: 16, transitional_differs: 0, reserved: 0, errors: 0, reserved_words: [0; 2] };
    let length = i32::try_from(domain.len()).unwrap_or(i32::MAX);
    // SAFETY: the domain and the result hold the lengths given, and the object is open.
    let written = unsafe {
        function(
            idna.pointer,
            domain.as_ptr(),
            length,
            result.as_mut_ptr(),
            room as i32,
            &raw mut info,
            &raw mut status,
        )
    };
    let Some(written) = usize::try_from(written).ok().filter(|&written| written < room) else {
        return Err(Failed::TooLong);
    };
    if status > ZERO_ERROR {
        return Err(Failed::Icu(status, "failed to convert name"));
    }
    result.truncate(written);

    Ok(Converted { result, transitional_differs: info.transitional_differs != 0, errors: info.errors, status })
}
