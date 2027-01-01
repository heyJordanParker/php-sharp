//! Which of the two copies of a function with floats in its loops runs, as `widths.cpp` of the compiler makes them.

use std::sync::atomic::AtomicU8;
use std::sync::atomic::Ordering;

const NARROW: u8 = 1;
const WIDE: u8 = 2;

/// What [`sharp_ask_width`] said, or 0 before.
#[unsafe(export_name = "sharp_width")]
static WIDTH: AtomicU8 = AtomicU8::new(0);

/// Whether the processor has every instruction of `x86-64-v3`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_ask_width() -> u8 {
    let width = if is_wide() { WIDE } else { NARROW };
    WIDTH.store(width, Ordering::Relaxed);

    width
}

#[cfg(target_arch = "x86_64")]
fn is_wide() -> bool {
    is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("lzcnt")
        && is_x86_feature_detected!("movbe")
}

#[cfg(not(target_arch = "x86_64"))]
const fn is_wide() -> bool {
    false
}
