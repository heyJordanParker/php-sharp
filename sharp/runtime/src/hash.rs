//! ext/hash's `hash` and `hash_equals`, and ext/standard's `password_hash` and `password_verify` with Argon2id.

use argon2::Algorithm;
use argon2::Argon2;
use argon2::Params;
use argon2::PasswordHasher;
use argon2::PasswordVerifier;
use argon2::Version;
use argon2::password_hash::phc::PasswordHash;
use sha2::Digest;
use sha2::Sha256;
use sha2::Sha512;

use crate::ValueError;
use crate::random::random_bytes;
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

/// PHP's `md5`: the digest as 32 lowercase hex digits, or its 16 bytes when `binary`.
#[must_use]
pub fn md5(data: &[u8], binary: bool) -> Vec<u8> {
    let digest = <md5::Md5 as md5::Digest>::digest(data);
    if binary { digest.to_vec() } else { bin2hex(&digest) }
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

/// PHP's `password_hash` with `PASSWORD_ARGON2ID` and its default options: the PHC string of 64 MiB, 4 passes and 1
/// lane, with a random 16-byte salt and a 32-byte hash.
///
/// # Panics
///
/// Panics when the system gives no memory or no random bytes, where PHP throws.
#[must_use]
pub fn password_hash(password: &[u8]) -> String {
    let (Ok(params), Ok(salt)) = (Params::new(64 * 1024, 4, 1, Some(32)), random_bytes(16)) else {
        panic!("password_hash(): PHP's Argon2id options are refused");
    };
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let hashed: Result<PasswordHash, _> = argon2.hash_password_with_salt(password, &salt);
    let Ok(hash) = hashed else {
        panic!("password_hash(): Argon2id got no memory");
    };

    hash.to_string()
}

/// PHP's `password_verify` of an Argon2 PHC string: false for any other text. The hash is computed with the options
/// the string names.
#[must_use]
pub fn password_verify(password: &[u8], hash: &[u8]) -> bool {
    std::str::from_utf8(hash)
        .ok()
        .and_then(|hash| PasswordHash::new(hash).ok())
        .is_some_and(|hash| Argon2::default().verify_password(password, &hash).is_ok())
}
