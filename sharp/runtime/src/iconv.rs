//! ext/iconv's conversions, by the system's own iconv, as PHP's engine calls it.

use std::ffi::CString;
use std::io::Error;

/// The encoding PHP counts characters in, of four bytes each.
pub const COUNTED: &[u8] = b"UCS-4LE";

/// Why a conversion failed, which PHP says in a warning or a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    WrongEncoding,
    Converter,
    Incomplete,
    Illegal,
    Unknown,
}

#[cfg_attr(target_os = "macos", link(name = "iconv"))]
unsafe extern "C" {
    fn iconv_open(to: *const libc::c_char, from: *const libc::c_char) -> *mut libc::c_void;
    fn iconv(
        converter: *mut libc::c_void,
        input: *mut *const libc::c_char,
        input_left: *mut usize,
        output: *mut *mut libc::c_char,
        output_left: *mut usize,
    ) -> usize;
    fn iconv_close(converter: *mut libc::c_void) -> libc::c_int;
}

struct Converter(*mut libc::c_void);

impl Drop for Converter {
    fn drop(&mut self) {
        // SAFETY: `iconv_open` gave it, and nothing else closes it.
        unsafe { iconv_close(self.0) };
    }
}

impl Converter {
    fn open(to: &[u8], from: &[u8]) -> Result<Self, Failure> {
        // C reads each name up to its first NUL.
        let name = |name: &[u8]| {
            CString::new(name.split(|&byte| byte == 0).next().unwrap_or_default()).map_err(|_| Failure::WrongEncoding)
        };
        let (to, from) = (name(to)?, name(from)?);
        // SAFETY: both names end in a NUL.
        let converter = unsafe { iconv_open(to.as_ptr(), from.as_ptr()) };
        if converter.addr() == usize::MAX {
            let refused = Error::last_os_error().raw_os_error() == Some(libc::EINVAL);

            return Err(if refused { Failure::WrongEncoding } else { Failure::Converter });
        }

        Ok(Self(converter))
    }

    /// One call, over what is left of `input`, or the flush where `input` is none. Appends what it writes to `output`,
    /// and answers the system's error.
    fn step(&self, input: Option<&mut &[u8]>, output: &mut Vec<u8>) -> Option<i32> {
        let mut room = [u8::MIN; 4096];
        let mut out = room.as_mut_ptr().cast::<libc::c_char>();
        let mut out_left = room.len();
        let done = match input {
            Some(input) => {
                let mut from = input.as_ptr().cast::<libc::c_char>();
                let mut left = input.len();
                // SAFETY: each pointer comes with the bytes left behind it.
                let done = unsafe { iconv(self.0, &raw mut from, &raw mut left, &raw mut out, &raw mut out_left) };
                *input = &input[input.len() - left..];
                done
            }
            // SAFETY: a flush reads no input.
            None => unsafe {
                iconv(self.0, std::ptr::null_mut(), std::ptr::null_mut(), &raw mut out, &raw mut out_left)
            },
        };
        let error = (done == usize::MAX).then(|| Error::last_os_error().raw_os_error().unwrap_or(0));
        output.extend_from_slice(&room[..room.len() - out_left]);

        error
    }
}

fn failure(error: i32) -> Failure {
    match error {
        libc::EINVAL => Failure::Incomplete,
        libc::EILSEQ => Failure::Illegal,
        _ => Failure::Unknown,
    }
}

/// PHP's `php_iconv_string`: `text` in the encoding `from`, written in the encoding `to`.
///
/// # Errors
///
/// Returns why the system converts no such text.
pub fn convert(text: &[u8], to: &[u8], from: &[u8]) -> Result<Vec<u8>, Failure> {
    let converter = Converter::open(to, from)?;
    let ignored = to.windows(8).any(|part| part.eq_ignore_ascii_case(b"//IGNORE"));
    let mut left = text;
    let mut output = Vec::with_capacity(text.len());
    while !left.is_empty() {
        match converter.step(Some(&mut left), &mut output) {
            None | Some(libc::E2BIG) => {}
            Some(libc::EILSEQ) if ignored => {
                if left.len() <= 1 {
                    break;
                }
                left = &left[1..];
            }
            Some(error) => return Err(failure(error)),
        }
    }
    while let Some(error) = converter.step(None, &mut output) {
        if error != libc::E2BIG {
            return Err(failure(error));
        }
    }

    Ok(output)
}
