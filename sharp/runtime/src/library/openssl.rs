//! ext/openssl.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;

use super::Function;
use super::at;
use super::bytes;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::openssl;
use crate::openssl::Openssl;
use crate::value::Key;
use crate::value::Text;

/// A certificate read from what PHP's functions take: its PEM or DER bytes, or `file://` and the path of its PEM.
struct Certificate {
    openssl: &'static Openssl,
    held: *mut c_void,
}

impl Certificate {
    fn read(openssl: &'static Openssl, given: &[u8]) -> Option<Self> {
        let file = given.strip_prefix(b"file://").filter(|path| !path.is_empty());
        let data = match file {
            Some(path) => std::fs::read(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(path)).ok()?,
            None => given.to_vec(),
        };
        let length = c_int::try_from(data.len()).ok()?;
        // SAFETY: the bytes live as long as the call, which copies the certificate out of them.
        let held = unsafe { (openssl.read)(data.as_ptr(), length, c_int::from(file.is_none())) };

        (!held.is_null()).then_some(Self { openssl, held })
    }

    /// The bytes of memory OpenSSL made for the caller, which it takes back.
    fn taken(&self, given: *mut u8, length: usize) -> Mixed {
        // SAFETY: OpenSSL gave `length` bytes there.
        let text = Mixed::text(unsafe { std::slice::from_raw_parts(given, length) });
        // SAFETY: nothing else holds the memory.
        unsafe { (self.openssl.release)(given.cast()) };

        text
    }

    /// The same, of a text that ends in NUL.
    fn written(&self, given: *mut c_char) -> Option<Mixed> {
        if given.is_null() {
            return None;
        }
        // SAFETY: OpenSSL ends the text in NUL.
        let length = unsafe { CStr::from_ptr(given) }.to_bytes().len();

        Some(self.taken(given.cast(), length))
    }

    /// The subject's or the issuer's entries, a name that comes twice holding a list.
    fn name(&self, issuer: c_int, short: c_int) -> Mixed {
        let mut entries = Array::new();
        // SAFETY: the certificate lives.
        let count = unsafe { (self.openssl.entry_count)(self.held, issuer) };
        for place in 0..count {
            let mut key = std::ptr::null();
            let mut value = std::ptr::null_mut();
            // SAFETY: the entry is one the name has, and both places take what it gives.
            let length = unsafe { (self.openssl.entry)(self.held, issuer, place, short, &raw mut key, &raw mut value) };
            let Ok(length) = usize::try_from(length) else {
                continue;
            };
            let value = self.taken(value, length);
            let key = Key::Text(Text::new(constant(key).to_vec()));
            let value = match entries.get(&key) {
                None => value,
                Some(Mixed::Array(mut list)) => {
                    list.push(value);
                    Mixed::Array(list)
                }
                Some(first) => Mixed::Array(Array::list([first, value])),
            };
            entries.insert(key, value);
        }

        Mixed::Array(entries)
    }

    /// The text of the time the certificate holds from or to, and the seconds since 1970 it names.
    fn validity(&self, to: c_int) -> (Mixed, i64) {
        let mut data = std::ptr::null();
        let mut length = 0;
        // SAFETY: the certificate lives, and both places take what it gives.
        let long_year = unsafe { (self.openssl.validity)(self.held, to, &raw mut data, &raw mut length) };
        let length = usize::try_from(length).unwrap_or(0);
        let text = match length {
            0 => &[][..],
            // SAFETY: the certificate holds the `length` bytes.
            _ => unsafe { std::slice::from_raw_parts(data, length) },
        };
        if long_year < 0 {
            names::warn("openssl_x509_parse(): Illegal ASN1 data type for timestamp");

            return (Mixed::text(text), -1);
        }
        let seconds = seconds(text, long_year == 1).unwrap_or_else(|| {
            let shown = String::from_utf8_lossy(text);
            names::warn(&format!("openssl_x509_parse(): Unable to parse time string {shown} correctly"));

            -1
        });

        (Mixed::text(text), seconds)
    }

    /// PHP's `openssl_x509_parse`, or none where a part of the certificate does not read.
    fn parsed(&self, short: c_int) -> Option<Array> {
        let openssl = self.openssl;
        let mut parsed = Array::new();
        let mut put = |name: &str, value: Mixed| {
            parsed.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
        };
        // SAFETY: the certificate lives, here and below.
        put("name", self.written(unsafe { (openssl.one_line)(self.held, 0) })?);
        put("subject", self.name(0, short));
        // SAFETY: as above.
        let hash = unsafe { (openssl.subject_hash)(self.held) };
        put("hash", Mixed::text(format!("{hash:08x}").as_bytes()));
        put("issuer", self.name(1, short));
        // SAFETY: as above.
        put("version", Mixed::Int(unsafe { (openssl.version)(self.held) }.into()));
        // SAFETY: as above.
        put("serialNumber", self.written(unsafe { (openssl.serial)(self.held, 0) })?);
        // SAFETY: as above.
        put("serialNumberHex", self.written(unsafe { (openssl.serial)(self.held, 1) })?);
        let ((from, from_seconds), (to, to_seconds)) = (self.validity(0), self.validity(1));
        put("validFrom", from);
        put("validTo", to);
        put("validFrom_time_t", Mixed::Int(from_seconds));
        put("validTo_time_t", Mixed::Int(to_seconds));
        let mut length = 0;
        // SAFETY: as above.
        let alias = unsafe { (openssl.alias)(self.held, &raw mut length) };
        if !alias.is_null() {
            // SAFETY: the certificate holds the `length` bytes.
            let alias = unsafe { std::slice::from_raw_parts(alias, usize::try_from(length).unwrap_or(0)) };
            put("alias", Mixed::text(alias));
        }
        let (mut short_name, mut long_name) = (std::ptr::null(), std::ptr::null());
        // SAFETY: as above.
        let signature = unsafe { (openssl.signature)(self.held, &raw mut short_name, &raw mut long_name) };
        put("signatureTypeSN", Mixed::text(constant(short_name)));
        put("signatureTypeLN", Mixed::text(constant(long_name)));
        put("signatureTypeNID", Mixed::Int(signature.into()));
        put("purposes", self.purposes(short));
        put("extensions", self.extensions()?);

        Some(parsed)
    }

    fn purposes(&self, short: c_int) -> Mixed {
        let mut purposes = Array::new();
        // SAFETY: OpenSSL counts its own purposes.
        let count = unsafe { (self.openssl.purpose_count)() };
        for place in 0..count {
            let mut name = std::ptr::null();
            let mut serves = [0; 2];
            // SAFETY: the purpose is one of those counted, and `serves` has both places.
            let id = unsafe { (self.openssl.purpose)(self.held, place, short, &raw mut name, serves.as_mut_ptr()) };
            let held = [Mixed::Bool(serves[0] != 0), Mixed::Bool(serves[1] != 0), Mixed::text(constant(name))];
            purposes.insert(Key::Word(id.into()), Mixed::Array(Array::list(held)));
        }

        Mixed::Array(purposes)
    }

    fn extensions(&self) -> Option<Mixed> {
        let mut extensions = Array::new();
        // SAFETY: the certificate lives.
        let count = unsafe { (self.openssl.extension_count)(self.held) };
        for place in 0..count {
            let mut numbered = [0 as c_char; 256];
            let (mut name, mut text, mut length) = (std::ptr::null(), std::ptr::null_mut(), 0);
            // SAFETY: the extension is one of those counted, and each place takes what it gives.
            let found = unsafe {
                let room = numbered.len() as c_int - 1;
                (self.openssl.extension)(
                    self.held,
                    place,
                    numbered.as_mut_ptr(),
                    room,
                    &raw mut name,
                    &raw mut text,
                    &raw mut length,
                )
            };
            if found == 0 {
                return None;
            }
            let key = Key::Text(Text::new(constant(name).to_vec()));
            extensions.insert(key, self.taken(text, usize::try_from(length).unwrap_or(0)));
        }

        Some(Mixed::Array(extensions))
    }
}

impl Drop for Certificate {
    fn drop(&mut self) {
        // SAFETY: the certificate is this one's alone.
        unsafe { (self.openssl.free_certificate)(self.held) };
    }
}

/// A name OpenSSL keeps, or holds in the caller's buffer.
fn constant<'held>(given: *const c_char) -> &'held [u8] {
    if given.is_null() {
        return b"";
    }
    // SAFETY: OpenSSL ends each name in NUL, and each is read before its place goes.
    unsafe { CStr::from_ptr(given) }.to_bytes()
}

/// The seconds since 1970 of `YYMMDDhhmmssZ`, or with a long year `YYYYMMDDhhmmssZ`, as PHP reads them.
fn seconds(text: &[u8], long_year: bool) -> Option<i64> {
    let digits = if long_year { 14 } else { 12 };
    let end = text.len().checked_sub(1).filter(|&end| end >= digits)?;
    let number = |from: usize, to: usize| std::str::from_utf8(text.get(from..to)?).ok()?.parse::<i64>().ok();
    let start = end - digits;
    let year = if long_year {
        number(start, start + 4)?
    } else {
        number(start, start + 2).map(|year| if year < 68 { year + 2000 } else { year + 1900 })?
    };
    let month = number(end - 10, end - 8)?;
    let day = number(end - 8, end - 6)?;
    // The days of the civil calendar, counted in years that start in March.
    let year = if month <= 2 { year - 1 } else { year };
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (month + 9).rem_euclid(12) + 2) / 5 + day - 1;
    let days = year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;

    Some(days * 86_400 + number(end - 6, end - 4)? * 3600 + number(end - 4, end - 2)? * 60 + number(end - 2, end)?)
}

pub(super) const OPENSSL: &[(&str, Function)] =
    &[("openssl_x509_parse(string $certificate, bool $short_names=)", |a| {
        let Some(openssl) = openssl::linked() else {
            return Err((b"Error".as_slice(), "Call to undefined function openssl_x509_parse()".to_owned()));
        };
        let short = c_int::from(a.get(1).is_none_or(|_| at(a, 1).to_bool()));
        let parsed = Certificate::read(openssl, &bytes(at(a, 0))).and_then(|certificate| certificate.parsed(short));

        Ok(parsed.map_or(Mixed::Bool(false), Mixed::Array))
    })];
