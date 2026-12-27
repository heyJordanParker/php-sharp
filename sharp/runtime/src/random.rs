//! ext/random's `random_bytes` and `random_int`, from the `rand` crate's secure generator, which each thread seeds
//! from the system's secure source.

use std::cell::Cell;
use std::sync::Once;
use std::time::SystemTime;

use rand::rngs::ThreadRng;
use rand::{Rng, RngCore};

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

/// PHP's `uniqid`: the prefix up to its first zero byte, then the clock's time in hex.
///
/// `more_entropy` adds a number below 10. No call of a thread sees the time of the one before it.
#[must_use]
#[expect(clippy::float_arithmetic, reason = "PHP's number is a fraction")]
pub fn uniqid(prefix: &[u8], more_entropy: bool) -> Vec<u8> {
    thread_local! {
        static LAST: Cell<u128> = const { Cell::new(0) };
    }
    let now = || SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_micros();
    let mut micros = now();
    while micros == LAST.get() {
        micros = now();
    }
    LAST.set(micros);
    let mut id = prefix.split(|&byte| byte == 0).next().unwrap_or_default().to_vec();
    let seconds = (micros / 1_000_000) as u32;
    let rest = (micros % 1_000_000) as u32 % 0x10_0000;
    id.extend_from_slice(format!("{seconds:08x}{rest:05x}").as_bytes());
    if more_entropy {
        let seed = f64::from(generator().next_u32()) / f64::from(u32::MAX) * 10.0;
        id.extend_from_slice(format!("{seed:.8}").as_bytes());
    }

    id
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
