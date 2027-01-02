//! Whole numbers as limbs of eight digits, the lowest first, which bcmath multiplies and divides in.

/// What a limb counts to: eight digits.
const LIMB: u32 = 100_000_000;

/// The products of two limbs that a place holds before it must carry. Each is below 10^16.
const ROWS: usize = 512;

/// The number as limbs.
pub(super) fn limbs(digits: &[u8]) -> Vec<u32> {
    digits.rchunks(8).map(|chunk| chunk.iter().fold(0, |limb, &digit| limb * 10 + u32::from(digit))).collect()
}

/// The eight digits of a limb, which halves it three times with each half in its own lane of one register.
fn spread(limb: u32) -> [u8; 8] {
    let fours = u64::from(limb / 10_000) | (u64::from(limb % 10_000) << 32);
    // In each lane, `* 10486 >> 20` divides by 100 and `* 103 >> 10` by 10.
    let high = ((fours * 10_486) >> 20) & 0x0000_007f_0000_007f;
    let twos = high | ((fours - high * 100) << 16);
    let high = ((twos * 103) >> 10) & 0x000f_000f_000f_000f;

    (high | ((twos - high * 10) << 8)).to_le_bytes()
}

/// The digits of the limbs, none that leads with a zero.
pub(super) fn unlimbed(limbs: &[u32]) -> Vec<u8> {
    let mut digits = vec![0; limbs.len() * 8];
    for (run, &limb) in digits.rchunks_exact_mut(8).zip(limbs) {
        run.copy_from_slice(&spread(limb));
    }
    let led = digits.iter().position(|&digit| digit != 0).unwrap_or(digits.len());
    digits.drain(..led);

    digits
}

/// The product of two numbers, with no zero above the highest limb.
pub(super) fn product(first: &[u32], second: &[u32]) -> Vec<u32> {
    let (short, long) = if first.len() < second.len() { (first, second) } else { (second, first) };
    let mut product =
        if transform::pays(short.len(), long.len()) { transform::product(short, long) } else { by_rows(short, long) };
    while product.last() == Some(&0) {
        product.pop();
    }

    product
}

/// [`product`] with each limb of the one by each of the other.
fn by_rows(short: &[u32], long: &[u32]) -> Vec<u32> {
    let mut places = vec![0u64; short.len() + long.len()];
    for (at, &one) in short.iter().enumerate() {
        for (place, &two) in places[at..].iter_mut().zip(long) {
            *place += u64::from(one) * u64::from(two);
        }
        if at % ROWS == ROWS - 1 {
            carry(&mut places);
        }
    }
    carry(&mut places);

    places.into_iter().map(|place| place as u32).collect()
}

/// Leaves each place below a limb's count.
fn carry(places: &mut [u64]) {
    let mut carried = 0;
    for place in places {
        let total = *place + carried;
        *place = total % u64::from(LIMB);
        carried = total / u64::from(LIMB);
    }
}

/// [`carry`] of places that may be below zero, which gives what the highest carries.
fn carry_signed(places: &mut [i64]) -> i64 {
    places.iter_mut().fold(0, |carried, place| {
        let total = *place + carried;
        *place = total.rem_euclid(i64::from(LIMB));

        total.div_euclid(i64::from(LIMB))
    })
}

/// The quotient of two whole numbers and what is left. The divisor has two limbs or more, and none above its highest
/// is zero.
///
/// It is long division, with a limb for a digit. The highest places of what is left say how many times the divisor
/// goes in, give or take one, so what is left may be below zero for a while, and the next limb makes up for it.
pub(super) fn divide(numerator: &[u32], divisor: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let width = divisor.len();
    if numerator.len() < width {
        return (Vec::new(), numerator.to_vec());
    }
    let mut left: Vec<i64> = numerator.iter().map(|&limb| i64::from(limb)).chain([0]).collect();
    let mut quotient = vec![0i64; numerator.len() - width + 1];
    let under = leading(divisor.iter().rev().map(|&limb| i64::from(limb)));
    for (row, at) in (0..quotient.len()).rev().enumerate() {
        let top = at + width;
        // The places hold what was taken with no carry, so the highest get theirs before they are read.
        let settled = if row % ROWS == ROWS - 1 { at } else { top.saturating_sub(4) };
        left[top] += carry_signed(&mut left[settled..top]);
        left[top - 1] += std::mem::take(&mut left[top]) * i64::from(LIMB);
        let times = ratio(leading(left[..top].iter().rev().copied()), under);
        take(&mut left[at..top], divisor, times);
        quotient[at] = times;
    }
    left.truncate(width);
    let mut above = carry_signed(&mut left);
    let mut last = 0;
    while above < 0 {
        take(&mut left, divisor, -1);
        above += carry_signed(&mut left);
        last -= 1;
    }
    let is_over = |left: &[i64]| left.iter().rev().copied().ge(divisor.iter().rev().map(|&limb| i64::from(limb)));
    while above > 0 || is_over(&left) {
        take(&mut left, divisor, 1);
        above += carry_signed(&mut left);
        last += 1;
    }
    quotient[0] += last;
    carry_signed(&mut quotient);

    let limbs = |places: Vec<i64>| places.into_iter().map(|place| place as u32).collect();

    (limbs(quotient), limbs(left))
}

/// The number that the places say, the highest first, in units of the third one.
#[allow(clippy::float_arithmetic, clippy::suboptimal_flops, reason = "the next limbs make up for what it rounds")]
fn leading(mut places: impl Iterator<Item = i64>) -> f64 {
    let limb = f64::from(LIMB);
    let mut next = || places.next().unwrap_or(0) as f64;

    (next() * limb + next()) * limb + next()
}

/// How many times the one goes into the other, to the nearest.
#[allow(clippy::float_arithmetic, reason = "as in `leading`")]
fn ratio(left: f64, under: f64) -> i64 {
    (left / under).round() as i64
}

/// Takes the divisor from the places a number of times, each place with no carry.
fn take(places: &mut [i64], divisor: &[u32], times: i64) {
    // The product of two numbers of 32 bits runs in SIMD.
    let by = times.unsigned_abs() as u32;
    let products = divisor.iter().map(|&limb| (u64::from(limb) * u64::from(by)).cast_signed());
    if times < 0 {
        places.iter_mut().zip(products).for_each(|(place, product)| *place += product);
    } else {
        places.iter_mut().zip(products).for_each(|(place, product)| *place -= product);
    }
}

/// The product of two long numbers by a number theoretic transform, which is exact.
///
/// It works modulo 2^64 - 2^32 + 1, a prime with a root of one of each order up to 2^32, and whose remainders need no
/// division. A limb of it has six digits, so no place of the product reaches the prime.
mod transform {
    use super::LIMB;

    const PRIME: u64 = 0xFFFF_FFFF_0000_0001;
    /// What 2^64 leaves, divided by the prime.
    const OVER: u64 = 0xFFFF_FFFF;
    /// Every number below the prime but zero is a power of this one.
    const GENERATOR: u64 = 7;
    /// What a limb of six digits counts to.
    const SMALL: u64 = 1_000_000;
    /// The most limbs of six digits that the shorter number may have: a place of the product adds up as many products.
    const MOST: usize = 1 << 24;

    /// Whether the transform is faster than each limb by each other.
    pub(super) fn pays(short: usize, long: usize) -> bool {
        let places = size(short, long);

        short.saturating_mul(4) < MOST * 3 && short.saturating_mul(long) / 20 > places * places.ilog2() as usize
    }

    /// The places of the transform for two numbers of as many limbs of eight digits.
    fn size(short: usize, long: usize) -> usize {
        ((short + long).div_ceil(3) * 4 + 8).next_power_of_two()
    }

    fn times(one: u64, two: u64) -> u64 {
        let product = u128::from(one) * u128::from(two);
        let (low, high) = (product as u64, (product >> 64) as u64);
        // 2^64 leaves 2^32 - 1, and 2^96 leaves -1.
        let (left, borrowed) = low.overflowing_sub(high >> 32);
        let left = if borrowed { left.wrapping_sub(OVER) } else { left };
        let (left, carried) = left.overflowing_add((high & OVER) * OVER);

        if carried { left.wrapping_add(OVER) } else { left }
    }

    /// The sum of a number of 64 bits and one below the prime.
    fn plus(one: u64, two: u64) -> u64 {
        let (sum, carried) = one.overflowing_add(two);

        if carried { sum.wrapping_add(OVER) } else { sum }
    }

    /// The difference of a number of 64 bits and one below the prime.
    fn minus(one: u64, two: u64) -> u64 {
        let (left, borrowed) = one.overflowing_sub(two);

        if borrowed { left.wrapping_sub(OVER) } else { left }
    }

    /// The number of 64 bits as one below the prime.
    fn least(number: u64) -> u64 {
        if number >= PRIME { number - PRIME } else { number }
    }

    fn power(mut base: u64, mut times_over: u64) -> u64 {
        let mut made = 1;
        while times_over > 0 {
            if times_over & 1 == 1 {
                made = times(made, base);
            }
            base = times(base, base);
            times_over >>= 1;
        }

        made
    }

    /// The powers of `root`, half as many as there are places.
    fn powers(root: u64, places: usize) -> Vec<u64> {
        std::iter::successors(Some(1), |&last| Some(least(times(last, root)))).take(places / 2).collect()
    }

    /// The transform, whose places come in the order of their reversed bits.
    fn forward(places: &mut [u64], roots: &[u64]) {
        let mut half = places.len() / 2;
        while half > 0 {
            let stride = roots.len() / half;
            for run in places.chunks_exact_mut(half * 2) {
                let (low, high) = run.split_at_mut(half);
                for ((one, two), &root) in low.iter_mut().zip(high).zip(roots.iter().step_by(stride)) {
                    let (first, second) = (*one, least(*two));
                    *one = plus(first, second);
                    *two = times(minus(first, second), root);
                }
            }
            half /= 2;
        }
    }

    /// Undoes [`forward`], but for a factor of as many as there are places.
    fn backward(places: &mut [u64], roots: &[u64]) {
        let mut half = 1;
        while half < places.len() {
            let stride = roots.len() / half;
            for run in places.chunks_exact_mut(half * 2) {
                let (low, high) = run.split_at_mut(half);
                for ((one, two), &root) in low.iter_mut().zip(high).zip(roots.iter().step_by(stride)) {
                    let (first, second) = (*one, least(times(*two, root)));
                    *one = plus(first, second);
                    *two = minus(first, second);
                }
            }
            half *= 2;
        }
    }

    /// The number in limbs of six digits, and zeros up to as many places.
    fn small(limbs: &[u32], places: usize) -> Vec<u64> {
        let mut small = Vec::with_capacity(places);
        for three in limbs.chunks(3) {
            let limb = |at: usize| u128::from(three.get(at).copied().unwrap_or(0));
            let count = u128::from(LIMB);
            let mut value = limb(0) + (limb(1) + limb(2) * count) * count;
            for _ in 0..4 {
                small.push((value % u128::from(SMALL)) as u64);
                value /= u128::from(SMALL);
            }
        }
        small.resize(places, 0);

        small
    }

    pub(super) fn product(short: &[u32], long: &[u32]) -> Vec<u32> {
        let places = size(short.len(), long.len());
        let root = power(GENERATOR, (PRIME - 1) / places as u64);
        let roots = powers(root, places);
        let mut one = small(short, places);
        forward(&mut one, &roots);
        if short == long {
            for place in &mut one {
                *place = times(*place, *place);
            }
        } else {
            let mut two = small(long, places);
            forward(&mut two, &roots);
            one.iter_mut().zip(two).for_each(|(place, other)| *place = times(*place, other));
        }
        backward(&mut one, &powers(power(root, places as u64 - 1), places));
        let part = power(places as u64, PRIME - 2);
        let mut carried = 0;
        for place in &mut one {
            let total = u128::from(least(times(*place, part))) + carried;
            *place = (total % u128::from(SMALL)) as u64;
            carried = total / u128::from(SMALL);
        }
        let mut limbs = Vec::with_capacity(short.len() + long.len() + 3);
        for four in one.chunks_exact(4).take((short.len() + long.len()).div_ceil(3)) {
            let mut value =
                four.iter().rev().fold(0u128, |value, &place| value * u128::from(SMALL) + u128::from(place));
            for _ in 0..3 {
                limbs.push((value % u128::from(LIMB)) as u32);
                value /= u128::from(LIMB);
            }
        }

        limbs
    }
}
