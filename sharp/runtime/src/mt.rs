//! ext/random's Mt19937 and the functions that draw from it.

use std::cell::RefCell;

use crate::DEPRECATION;
use crate::ValueError;
use crate::Warn;
use crate::random::random_bytes;

const N: usize = 624;
const M: usize = 397;
const SPREAD: u32 = 1_812_433_253;

struct Twister {
    state: [u32; N],
    count: usize,
    legacy: bool,
}

impl Twister {
    fn seeded(seed: u32, legacy: bool) -> Twister {
        let mut state = [seed; N];
        for at in 1..N {
            let previous = state[at - 1];
            state[at] = SPREAD.wrapping_mul(previous ^ (previous >> 30)).wrapping_add(at as u32);
        }
        let mut twister = Twister { state, count: N, legacy };
        twister.reload();

        twister
    }

    fn reload(&mut self) {
        for at in 0..N {
            let (one, two) = (self.state[at], self.state[(at + 1) % N]);
            let mixed = (one & 0x8000_0000) | (two & 0x7FFF_FFFF);
            let low = if self.legacy { one & 1 } else { two & 1 };
            self.state[at] = self.state[(at + M) % N] ^ (mixed >> 1) ^ (low.wrapping_neg() & 0x9908_b0df);
        }
        self.count = 0;
    }

    fn next(&mut self) -> u32 {
        if self.count >= N {
            self.reload();
        }
        let mut drawn = self.state[self.count];
        self.count += 1;
        drawn ^= drawn >> 11;
        drawn ^= (drawn << 7) & 0x9d2c_5680;
        drawn ^= (drawn << 15) & 0xefc6_0000;

        drawn ^ (drawn >> 18)
    }

    fn below(&mut self, most: u64) -> u64 {
        if let Ok(most) = u32::try_from(most) {
            let Some(bound) = most.checked_add(1) else {
                return u64::from(self.next());
            };
            if bound.is_power_of_two() {
                return u64::from(self.next() & most);
            }
            let limit = u32::MAX - (u32::MAX % bound) - 1;
            loop {
                let drawn = self.next();
                if drawn <= limit {
                    return u64::from(drawn % bound);
                }
            }
        }
        let mut wide = || u64::from(self.next()) | (u64::from(self.next()) << 32);
        let Some(bound) = most.checked_add(1) else {
            return wide();
        };
        if bound.is_power_of_two() {
            return wide() & most;
        }
        let limit = u64::MAX - (u64::MAX % bound) - 1;
        loop {
            let drawn = wide();
            if drawn <= limit {
                return drawn % bound;
            }
        }
    }
}

thread_local! {
    static TWISTER: RefCell<Option<Box<Twister>>> = const { RefCell::new(None) };
}

#[allow(clippy::little_endian_bytes, reason = "random bytes have no order")]
fn random_seed() -> u32 {
    let mut seed = [0; 4];
    seed.copy_from_slice(&random_bytes(4).unwrap_or_else(|error| panic!("{}", error.0)));

    u32::from_le_bytes(seed)
}

fn twisted<Drawn>(draw: impl FnOnce(&mut Twister) -> Drawn) -> Drawn {
    TWISTER
        .with_borrow_mut(|twister| draw(twister.get_or_insert_with(|| Box::new(Twister::seeded(random_seed(), false)))))
}

/// PHP's `mt_srand`, where `mode` 1 is `MT_RAND_PHP`.
pub fn mt_srand(seed: Option<i64>, mode: i64, warn: &mut Warn<'_>) {
    let legacy = mode == 1;
    if legacy {
        warn(&format!("{DEPRECATION}The MT_RAND_PHP variant of Mt19937 is deprecated"));
    }
    let seed = seed.map_or_else(random_seed, |seed| seed as u32);
    TWISTER.set(Some(Box::new(Twister::seeded(seed, legacy))));
}

/// PHP's `mt_rand` with no argument.
#[must_use]
pub fn mt_rand() -> i64 {
    twisted(|twister| i64::from(twister.next() >> 1))
}

/// One of the `count` numbers from 0, as PHP's `array_rand` draws it.
pub(crate) fn below_count(count: usize) -> usize {
    twisted(|twister| twister.below(count.saturating_sub(1) as u64) as usize)
}

/// PHP's `mt_rand` from `least` to `most`.
///
/// # Errors
///
/// Returns PHP's `ValueError` when `most` is below `least`.
#[allow(clippy::float_arithmetic, reason = "MT_RAND_PHP scales with a float")]
pub fn mt_rand_between(least: i64, most: i64) -> Result<i64, ValueError> {
    if most < least {
        return Err(ValueError("mt_rand(): Argument #2 ($max) must be greater than or equal to argument #1 ($min)"));
    }

    Ok(twisted(|twister| {
        if !twister.legacy {
            return least.wrapping_add(twister.below(most.wrapping_sub(least) as u64) as i64);
        }
        let drawn = f64::from(twister.next() >> 1);
        let offset = (most as f64 - least as f64 + 1.0) * (drawn / 2_147_483_648.0);

        least.wrapping_add(offset as u64 as i64)
    }))
}
