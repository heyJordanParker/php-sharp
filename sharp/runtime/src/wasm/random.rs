//! ext/random's `random_bytes` and `random_int`, from the secure source of the module's host.

use crate::ValueError;
use crate::wasm::host;

/// PHP's `random_bytes`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 1.
pub fn random_bytes(length: i64) -> Result<Vec<u8>, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|&length| length > 0) else {
        return Err(ValueError("random_bytes(): Argument #1 ($length) must be greater than 0"));
    };
    let mut bytes = vec![0; length];
    // SAFETY: the host fills the bytes before the call returns.
    unsafe { host::random(bytes.as_mut_ptr(), length) };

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
    let word = || {
        let mut bytes = [0; 8];
        // SAFETY: the host fills the bytes before the call returns.
        unsafe { host::random(bytes.as_mut_ptr(), bytes.len()) };

        bytes.into_iter().fold(0, |word, byte| (word << 8) | u64::from(byte))
    };
    let most = max.wrapping_sub(min).cast_unsigned();
    let Some(count) = most.checked_add(1) else {
        return Ok(word().cast_signed());
    };
    // As PHP's `php_random_range64`: what is above the last whole multiple of the count is drawn again.
    let end = u64::MAX - (u64::MAX % count + 1) % count;
    let drawn = loop {
        let drawn = word();
        if drawn <= end {
            break drawn;
        }
    };

    Ok(min.wrapping_add((drawn % count).cast_signed()))
}

/// What the `getrandom` of another crate fills its bytes by, which sharp/bin/wasm-runtime has it call.
///
/// # Safety
///
/// `bytes` points at room for `length` bytes.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(bytes: *mut u8, length: usize) -> Result<(), getrandom::Error> {
    // SAFETY: the caller's contract above, and the host fills the bytes before the call returns.
    unsafe { host::random(bytes, length) };

    Ok(())
}

fn of_ring(bytes: &mut [u8]) -> Result<(), getrandom_of_ring::Error> {
    // SAFETY: the host fills the bytes before the call returns.
    unsafe { host::random(bytes.as_mut_ptr(), bytes.len()) };

    Ok(())
}

getrandom_of_ring::register_custom_getrandom!(of_ring);
