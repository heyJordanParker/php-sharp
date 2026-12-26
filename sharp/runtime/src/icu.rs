//! ICU, where the program links it, and ext/intl's last error, which its functions keep.

use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_void;

/// `UErrorCode`: above 0 is a failure.
pub type Status = i32;

pub const ZERO_ERROR: Status = 0;
pub const BUFFER_OVERFLOW_ERROR: Status = 15;

/// ICU's functions, in the order intl/icu.c lists them.
#[repr(C)]
pub struct Icu {
    to_utf16: unsafe extern "C" fn(*mut u16, i32, *mut i32, *const u8, i32, *mut Status) -> *mut u16,
    to_utf8: unsafe extern "C" fn(*mut u8, i32, *mut i32, *const u16, i32, *mut Status) -> *mut u8,
    error_name: unsafe extern "C" fn(Status) -> *const c_char,
    nfc: Instance,
    nfd: Instance,
    nfkc: Instance,
    nfkd: Instance,
    nfkc_casefold: Instance,
    normalize: unsafe extern "C" fn(*const c_void, *const u16, i32, *mut u16, i32, *mut Status) -> i32,
    is_normalized: unsafe extern "C" fn(*const c_void, *const u16, i32, *mut Status) -> i8,
}

type Instance = unsafe extern "C" fn(*mut Status) -> *const c_void;

unsafe extern "C" {
    safe fn sharp_icu() -> *const c_void;
}

/// ICU, or none where the program links none.
#[must_use]
pub fn linked() -> Option<&'static Icu> {
    // SAFETY: what intl/icu.c returns is a table of this shape that lasts as long as the program.
    unsafe { sharp_icu().cast::<Icu>().as_ref() }
}

/// The five forms of `Normalizer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Nfd,
    Nfkd,
    Nfc,
    Nfkc,
    NfkcCasefold,
}

impl Form {
    /// The form of PHP's number for it.
    #[must_use]
    pub fn of(number: i64) -> Option<Self> {
        match number {
            0x4 => Some(Self::Nfd),
            0x8 => Some(Self::Nfkd),
            0x10 => Some(Self::Nfc),
            0x20 => Some(Self::Nfkc),
            0x30 => Some(Self::NfkcCasefold),
            _ => None,
        }
    }
}

impl Icu {
    /// The name ICU has for an error.
    #[must_use]
    pub fn error_name(&self, status: Status) -> String {
        // SAFETY: the function takes any code.
        let name = unsafe { (self.error_name)(status) };
        // SAFETY: ICU gives a text that ends in a NUL for every code, and keeps it.
        let name = unsafe { CStr::from_ptr(name) };

        name.to_string_lossy().into_owned()
    }

    /// The text as UTF-16.
    ///
    /// # Errors
    ///
    /// Returns ICU's status for a text that is not UTF-8, or too long for ICU.
    pub fn utf16(&self, text: &[u8]) -> Result<Vec<u16>, Status> {
        let length = i32::try_from(text.len()).map_err(|_| BUFFER_OVERFLOW_ERROR)?;
        // A text holds no more units of UTF-16 than bytes of UTF-8.
        let mut units = vec![0; text.len()];
        let mut written = 0;
        let mut status = ZERO_ERROR;
        // SAFETY: the places hold the length given, and the text holds its own.
        unsafe {
            (self.to_utf16)(units.as_mut_ptr(), length, &raw mut written, text.as_ptr(), length, &raw mut status)
        };
        if status > ZERO_ERROR {
            return Err(status);
        }
        units.truncate(usize::try_from(written).unwrap_or_default());

        Ok(units)
    }

    /// The units as UTF-8.
    ///
    /// # Errors
    ///
    /// Returns ICU's status for units that are not UTF-16.
    pub fn utf8(&self, units: &[u16]) -> Result<Vec<u8>, Status> {
        let length = i32::try_from(units.len()).map_err(|_| BUFFER_OVERFLOW_ERROR)?;
        // A unit of UTF-16 takes 3 bytes of UTF-8 at most.
        let mut text = vec![0; units.len().saturating_mul(3)];
        let room = i32::try_from(text.len()).map_err(|_| BUFFER_OVERFLOW_ERROR)?;
        let mut written = 0;
        let mut status = ZERO_ERROR;
        // SAFETY: the places hold the lengths given.
        unsafe { (self.to_utf8)(text.as_mut_ptr(), room, &raw mut written, units.as_ptr(), length, &raw mut status) };
        if status > ZERO_ERROR {
            return Err(status);
        }
        text.truncate(usize::try_from(written).unwrap_or_default());

        Ok(text)
    }

    fn normalizer(&self, form: Form) -> Result<*const c_void, Status> {
        let instance = match form {
            Form::Nfd => self.nfd,
            Form::Nfkd => self.nfkd,
            Form::Nfc => self.nfc,
            Form::Nfkc => self.nfkc,
            Form::NfkcCasefold => self.nfkc_casefold,
        };
        let mut status = ZERO_ERROR;
        // SAFETY: ICU keeps the normalizer it gives.
        let normalizer = unsafe { instance(&raw mut status) };
        if status > ZERO_ERROR {
            return Err(status);
        }

        Ok(normalizer)
    }

    /// The units in the form.
    ///
    /// # Errors
    ///
    /// Returns ICU's status.
    pub fn normalized(&self, form: Form, units: &[u16]) -> Result<Vec<u16>, Status> {
        let normalizer = self.normalizer(form)?;
        let length = i32::try_from(units.len()).map_err(|_| BUFFER_OVERFLOW_ERROR)?;
        let mut room = length.saturating_mul(if matches!(form, Form::Nfd | Form::Nfkd) { 3 } else { 1 });
        loop {
            let mut written = vec![0; usize::try_from(room).unwrap_or_default()];
            let mut status = ZERO_ERROR;
            let (from, into) = (units.as_ptr(), written.as_mut_ptr());
            // SAFETY: the places hold the lengths given, and the normalizer is ICU's.
            let needed = unsafe { (self.normalize)(normalizer, from, length, into, room, &raw mut status) };
            if needed > room {
                room = needed;
                continue;
            }
            if status > ZERO_ERROR {
                return Err(status);
            }
            written.truncate(usize::try_from(needed).unwrap_or_default());

            return Ok(written);
        }
    }

    /// Whether the units are in the form.
    ///
    /// # Errors
    ///
    /// Returns ICU's status.
    pub fn is_normalized(&self, form: Form, units: &[u16]) -> Result<bool, Status> {
        let normalizer = self.normalizer(form)?;
        let length = i32::try_from(units.len()).map_err(|_| BUFFER_OVERFLOW_ERROR)?;
        let mut status = ZERO_ERROR;
        // SAFETY: the units hold their length, and the normalizer is ICU's.
        let answer = unsafe { (self.is_normalized)(normalizer, units.as_ptr(), length, &raw mut status) };
        if status > ZERO_ERROR {
            return Err(status);
        }

        Ok(answer != 0)
    }
}

thread_local! {
    /// The status of the last function of intl, and what it said of it.
    static LAST: RefCell<(Status, Option<String>)> = const { RefCell::new((ZERO_ERROR, None)) };
}

/// Keeps what a function of intl ran into, as `intl_error_set` does.
pub fn set_error(status: Status, message: Option<String>) {
    LAST.set((status, message));
}

/// The status and message of the last function of intl.
#[must_use]
pub fn last_error() -> (Status, Option<String>) {
    LAST.with_borrow(Clone::clone)
}
