//! ext/random's `random_bytes`, from the system's secure source, and `random_int`, from the `rand` crate's secure
//! generator, which each thread seeds from it.

use std::sync::Once;

use rand::Rng;
use rand::rngs::ThreadRng;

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
#[inline]
pub fn random_int(min: i64, max: i64) -> Result<i64, ValueError> {
    if min > max {
        return Err(ValueError("random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)"));
    }

    let mut generator = generator();
    // Bounds that fit 32 bits draw half the bits.
    Ok(match (i32::try_from(min), i32::try_from(max)) {
        (Ok(min), Ok(max)) => i64::from(generator.random_range(min..=max)),
        _ => generator.random_range(min..=max),
    })
}

/// This thread's generator, which a process that forks seeds anew before its child goes on, so the two never draw the
/// same numbers.
#[inline]
fn generator() -> ThreadRng {
    static WATCHED: Once = Once::new();
    WATCHED.call_once(|| {
        // SAFETY: the handler is a function, which lives as long as the program.
        let failed = unsafe { libc::pthread_atfork(None, None, Some(reseed)) };
        assert!(failed == 0, "the system took no handler for a fork");
    });

    rand::rng()
}

/// Runs in the child of a fork, where the thread that forked is the only one.
extern "C" fn reseed() {
    assert!(rand::rng().reseed().is_ok(), "the system gave no random bytes");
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
