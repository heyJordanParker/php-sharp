//! ext/random's `random_bytes`, from the system's secure source.

use crate::ValueError;

/// PHP's `random_bytes`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 1.
///
/// # Panics
///
/// Panics when the system gives no random bytes, where PHP throws.
pub fn random_bytes(length: i64) -> Result<Vec<u8>, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|&length| length > 0) else {
        return Err(ValueError("random_bytes(): Argument #1 ($length) must be greater than 0"));
    };
    let mut bytes = vec![0; length];
    fill(&mut bytes);

    Ok(bytes)
}

#[cfg(target_vendor = "apple")]
fn fill(bytes: &mut [u8]) {
    // SAFETY: the call writes `bytes`, for its length.
    unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) }
}

#[cfg(not(target_vendor = "apple"))]
fn fill(mut bytes: &mut [u8]) {
    while !bytes.is_empty() {
        // SAFETY: the call writes at most the length of `bytes`.
        let written = unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
        match usize::try_from(written) {
            Ok(written) => bytes = &mut bytes[written..],
            Err(_) => assert!(
                std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted,
                "the system gave no random bytes"
            ),
        }
    }
}
