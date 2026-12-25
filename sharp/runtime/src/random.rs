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
#[inline]
pub fn random_bytes(length: i64) -> Result<Vec<u8>, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|&length| length > 0) else {
        return Err(ValueError("random_bytes(): Argument #1 ($length) must be greater than 0"));
    };
    let mut bytes = vec![0; length];
    fill(&mut bytes);

    Ok(bytes)
}

/// PHP's `random_int`: an int from `min` to `max`, each as likely.
///
/// # Errors
///
/// Returns PHP's `ValueError` when `min` is above `max`.
pub fn random_int(min: i64, max: i64) -> Result<i64, ValueError> {
    if min > max {
        return Err(ValueError("random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)"));
    }
    let span = max.wrapping_sub(min).cast_unsigned();
    let drawn = || {
        let mut bytes = [0; 8];
        fill(&mut bytes);

        bytes.iter().fold(0, |value, &byte| (value << 8) | u64::from(byte))
    };
    let Some(count) = span.checked_add(1) else {
        return Ok(drawn().cast_signed());
    };
    // The draws past the last whole run of `count` would favor the low ints.
    let limit = u64::MAX - (u64::MAX - span) % count;
    let mut value = drawn();
    while value > limit {
        value = drawn();
    }

    Ok(min.wrapping_add((value % count).cast_signed()))
}

#[cfg(target_vendor = "apple")]
fn fill(bytes: &mut [u8]) {
    // SAFETY: the call writes `bytes`, for its length.
    unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) }
}

#[cfg(not(target_vendor = "apple"))]
#[inline]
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
