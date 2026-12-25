//! ext/random's `random_bytes` and `random_int`, from the `rand` crate's secure generator, which each thread seeds
//! from the system's secure source.

use std::sync::Once;

use rand::{Rng, RngCore};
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
/// Panics when the system gives no random bytes to seed the generator, where PHP throws.
#[inline]
pub fn random_bytes(length: i64) -> Result<Vec<u8>, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|&length| length > 0) else {
        return Err(ValueError("random_bytes(): Argument #1 ($length) must be greater than 0"));
    };
    let mut bytes = vec![0; length];
    generator().fill_bytes(&mut bytes);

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
