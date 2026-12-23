//! ext/hash's `hash` and `hash_equals`.

use sha2::Digest;
use sha2::Sha256;
use sha2::Sha512;

use crate::ValueError;
use crate::string::bin2hex;

/// PHP's `hash`, in hex.
///
/// # Errors
///
/// Returns a `ValueError` for an algorithm other than `sha256` and `sha512`.
pub fn hash(algorithm: &[u8], data: &[u8]) -> Result<Vec<u8>, ValueError> {
    if algorithm.eq_ignore_ascii_case(b"sha256") {
        Ok(bin2hex(&Sha256::digest(data)))
    } else if algorithm.eq_ignore_ascii_case(b"sha512") {
        Ok(bin2hex(&Sha512::digest(data)))
    } else {
        Err(ValueError("hash(): only the sha256 and sha512 algorithms are built"))
    }
}

/// PHP's `hash_equals`: it reads all of `given` whatever the two hold, so its time tells nothing about `known`.
#[must_use]
pub fn hash_equals(known: &[u8], given: &[u8]) -> bool {
    if known.len() != given.len() {
        return false;
    }
    let difference = known.iter().zip(given).fold(0, |difference, (known, given)| difference | (known ^ given));

    std::hint::black_box(difference) == 0
}
