//! PHP's functions as compiled code calls them, by C's calling convention.

use crate::math;

/// The functions of one float that give one.
macro_rules! of_one_float {
    ($($symbol:ident $function:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(value: f64) -> f64 {
            math::$function(value)
        }
    )* };
}

of_one_float! {
    sharp_abs_float abs_float,
    sharp_acos acos,
    sharp_asin asin,
    sharp_atan atan,
    sharp_ceil ceil,
    sharp_cos cos,
    sharp_exp exp,
    sharp_floor floor,
    sharp_log10 log10,
    sharp_sin sin,
    sharp_sqrt sqrt,
    sharp_tan tan,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_atan2(y: f64, x: f64) -> f64 {
    math::atan2(y, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_log(value: f64) -> f64 {
    math::log(value, None).unwrap_or(f64::NAN)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_round(value: f64, places: i64) -> f64 {
    math::round(value, places, math::RoundingMode::HalfAwayFromZero)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_finite(value: f64) -> bool {
    math::is_finite(value)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_nan(value: f64) -> bool {
    math::is_nan(value)
}

/// PHP's `**` of two floats.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_pow(base: f64, exponent: f64) -> f64 {
    base.powf(exponent)
}
