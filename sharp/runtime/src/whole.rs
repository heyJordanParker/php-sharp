//! Integers of any size, by the methods of Knuth's "The Art of Computer Programming", volume 2, section 4.3.1.
//!
//! Most integers that need more than a machine's word need a few of them, for which those methods are the fastest. The
//! `num_bigint` crate takes over where the integers are long enough for its own to be.

use std::cmp::Ordering;

use num_bigint::BigUint;

/// How many words the shorter of two factors has at most that are multiplied here.
const FACTOR: usize = 32;

/// How many words an integer has at most that is read or written in decimal here.
const WRITTEN: usize = 256;

/// The greatest power of ten that fits in a word, and how many zeros it has.
const TENS: u64 = 10_000_000_000_000_000_000;
const ZEROS: usize = 19;

/// An integer, from its lowest word on, with no zero above its highest. Zero has no word, and is not below zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Whole {
    is_below: bool,
    words: Vec<u64>,
}

/// An integer that is read where it is.
#[derive(Clone, Copy)]
pub(crate) struct Lent<'words> {
    is_below: bool,
    words: &'words [u64],
}

/// An integer of two words at most.
pub(crate) struct Small {
    is_below: bool,
    words: [u64; 2],
}

impl Small {
    pub(crate) fn of(value: i128) -> Self {
        let size = value.unsigned_abs();

        Self { is_below: value < 0, words: [size as u64, (size >> 64) as u64] }
    }

    pub(crate) fn lent(&self) -> Lent<'_> {
        Lent { is_below: self.is_below, words: trimmed(&self.words) }
    }
}

impl Whole {
    fn new(is_below: bool, mut words: Vec<u64>) -> Self {
        words.truncate(trimmed(&words).len());

        Self { is_below: is_below && !words.is_empty(), words }
    }

    pub(crate) fn lent(&self) -> Lent<'_> {
        Lent { is_below: self.is_below, words: &self.words }
    }

    /// The integer of digits, after a `-` or none.
    pub(crate) fn read(text: &[u8]) -> Option<Self> {
        let digits = text.strip_prefix(b"-").unwrap_or(text);
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let is_below = digits.len() < text.len();
        if digits.len() > WRITTEN * ZEROS {
            return Some(Self::new(is_below, BigUint::parse_bytes(digits, 10)?.to_u64_digits()));
        }
        let mut words: Vec<u64> = Vec::with_capacity(digits.len() / ZEROS + 1);
        let (first, rest) = digits.split_at(digits.len() % ZEROS);
        for part in std::iter::once(first).chain(rest.chunks(ZEROS)) {
            let mut carry = part.iter().fold(0, |value, digit| value * 10 + u64::from(digit - b'0'));
            for word in &mut words {
                (*word, carry) = word.carrying_mul(TENS, carry);
            }
            words.push(carry);
        }

        Some(Self::new(is_below, words))
    }

    /// Ten times itself so many times.
    pub(crate) fn power_of_ten(zeros: u32) -> Self {
        let mut power = Self { is_below: false, words: vec![1] };
        let mut left = zeros;
        while left > 0 {
            let step = left.min(ZEROS as u32);
            power = power.lent().times(Small::of(i128::from(10u64.pow(step))).lent());
            left -= step;
        }

        power
    }

    /// The integer in an `i128`, where it is within `most` of zero.
    pub(crate) fn within(&self, most: u128) -> Option<i128> {
        let size = match *self.words {
            [] => 0,
            [low] => u128::from(low),
            [low, high] => joined(low, high),
            _ => return None,
        };
        let size = i128::try_from(size).ok().filter(|_| size <= most)?;

        Some(if self.is_below { -size } else { size })
    }

    /// The digits, without a sign.
    pub(crate) fn digits(&self) -> Vec<u8> {
        if self.words.len() > WRITTEN {
            return long(&self.words).to_string().into_bytes();
        }
        let mut words = self.words.clone();
        let mut digits = Vec::with_capacity(words.len() * (ZEROS + 1) + 1);
        while !words.is_empty() {
            let mut rest = 0;
            for word in words.iter_mut().rev() {
                (*word, rest) = divided(rest, *word, TENS);
            }
            words.truncate(trimmed(&words).len());
            // The highest digits are written without zeros before them.
            let mut count = 0;
            while rest > 0 || !words.is_empty() && count < ZEROS {
                digits.push(b'0' + (rest % 10) as u8);
                rest /= 10;
                count += 1;
            }
        }
        if digits.is_empty() {
            digits.push(b'0');
        }
        digits.reverse();

        digits
    }

    pub(crate) fn is_below(&self) -> bool {
        self.is_below
    }
}

impl Lent<'_> {
    pub(crate) fn is_zero(self) -> bool {
        self.words.is_empty()
    }

    pub(crate) fn negated(self) -> Self {
        Self { is_below: !self.is_below && !self.is_zero(), ..self }
    }

    #[inline(always)]
    pub(crate) fn plus(self, other: Self) -> Whole {
        let (is_below, words) = if self.is_below == other.is_below {
            (self.is_below, sum(self.words, other.words))
        } else if order(self.words, other.words).is_lt() {
            (other.is_below, difference(other.words, self.words))
        } else {
            (self.is_below, difference(self.words, other.words))
        };

        Whole::new(is_below, words)
    }

    #[inline(always)]
    pub(crate) fn times(self, other: Self) -> Whole {
        let (one, other_words) = (self.words, other.words);
        let words = if one.len() < other_words.len() { product(other_words, one) } else { product(one, other_words) };

        Whole::new(self.is_below != other.is_below, words)
    }

    /// The quotient without what is left, or none for a divisor of zero.
    pub(crate) fn over(self, divisor: Self) -> Option<Whole> {
        let mut quotient = vec![0; (self.words.len() + 1).saturating_sub(divisor.words.len())];
        divide(self.words, divisor.words, |at, word| quotient[at] = word)?;

        Some(Whole::new(self.is_below != divisor.is_below, quotient))
    }

    /// What is left of a division, which is below zero where the dividend is, or none for a divisor of zero.
    pub(crate) fn rest(self, divisor: Self) -> Option<Whole> {
        divide(self.words, divisor.words, |_, _| {}).map(|rest| Whole::new(self.is_below, rest))
    }
}

impl PartialEq for Lent<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Lent<'_> {}

impl PartialOrd for Lent<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Lent<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_below, other.is_below) {
            (false, false) => order(self.words, other.words),
            (true, true) => order(other.words, self.words),
            (is_below, _) => {
                if is_below {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
        }
    }
}

/// The words without the zeros above the highest one.
fn trimmed(words: &[u64]) -> &[u64] {
    let zeros = words.iter().rev().take_while(|word| **word == 0).count();

    &words[..words.len() - zeros]
}

fn order(one: &[u64], other: &[u64]) -> Ordering {
    one.len().cmp(&other.len()).then_with(|| one.iter().rev().cmp(other.iter().rev()))
}

fn long(words: &[u64]) -> BigUint {
    BigUint::new(words.iter().flat_map(|word| [*word as u32, (*word >> 32) as u32]).collect())
}

/// The product of two integers, the second of which has no more words.
fn product(one: &[u64], other: &[u64]) -> Vec<u64> {
    let Some((&first, factors)) = other.split_first() else {
        return Vec::new();
    };
    if other.len() > FACTOR {
        return (long(one) * long(other)).to_u64_digits();
    }
    let mut words = Vec::with_capacity(one.len() + other.len());
    let mut carry = 0;
    words.extend(one.iter().map(|digit| {
        let word;
        (word, carry) = digit.carrying_mul(first, carry);
        word
    }));
    words.push(carry);
    for (at, &factor) in factors.iter().enumerate() {
        let mut carry = 0;
        for (word, digit) in words[at + 1..].iter_mut().zip(one) {
            (*word, carry) = digit.carrying_mul_add(factor, *word, carry);
        }
        words.push(carry);
    }

    words
}

/// Gives `quotient` each word of the quotient with its place, and then what is left, or none for a divisor of zero.
#[inline(always)]
fn divide(words: &[u64], divisor: &[u64], mut quotient: impl FnMut(usize, u64)) -> Option<Vec<u64>> {
    let count = divisor.len();
    let &highest = divisor.last()?;
    if words.len() < count {
        return Some(words.to_vec());
    }
    if count == 1 {
        let mut rest = 0;
        for (at, &word) in words.iter().enumerate().rev() {
            let found;
            (found, rest) = divided(rest, word, highest);
            quotient(at, found);
        }

        return Some(vec![rest]);
    }
    // With the divisor's highest bit set, the first guess of a word is two too much at most.
    let shift = highest.leading_zeros();
    if let [low, high] = *divisor {
        let [low, high] = halves(joined(low, high) << shift);
        let word = |at: usize| {
            let below = if at == 0 { 0 } else { words[at - 1] };

            words.get(at).map_or(0, |word| word << shift) | below.unbounded_shr(u64::BITS - shift)
        };
        let count = words.len();
        let mut left = joined(word(count - 1), word(count));
        for at in (0..count - 1).rev() {
            let [middle, top] = halves(left);
            let (guess, after) = guessed([word(at), middle, top], low, high);
            left = after.wrapping_sub(u128::from(guess) * u128::from(low));
            quotient(at, guess);
        }

        return Some(halves(left >> shift).to_vec());
    }
    let mut few = [0; FACTOR];
    let mut many = Vec::new();
    let divisor = if count <= FACTOR {
        few[..count].copy_from_slice(divisor);
        &mut few[..count]
    } else {
        many.extend_from_slice(divisor);
        many.as_mut_slice()
    };
    raise(divisor, shift);
    let mut left = Vec::with_capacity(words.len() + 1);
    left.extend_from_slice(words);
    let above = raise(&mut left, shift);
    left.push(above);
    let [.., second, first] = *divisor else {
        return None;
    };
    for at in (0..left.len() - count).rev() {
        let part = &mut left[at..=at + count];
        let [.., third, low, high] = *part else {
            return None;
        };
        let (mut guess, _) = guessed([third, low, high], second, first);
        if guess == 0 {
            continue;
        }
        while take_times(part, divisor, guess) {
            // The guess was too much, so all that was taken goes back.
            give_times(part, divisor, guess);
            guess -= 1;
        }
        quotient(at, guess);
    }
    left.truncate(count);
    lower(&mut left, shift);

    Some(left)
}

fn sum(one: &[u64], other: &[u64]) -> Vec<u64> {
    let (long, short) = if one.len() < other.len() { (other, one) } else { (one, other) };
    let mut words = Vec::with_capacity(long.len() + 1);
    let (low, high) = long.split_at(short.len());
    let mut carry = false;
    let mut add = |one: u64, other: u64| {
        let word;
        (word, carry) = one.carrying_add(other, carry);
        word
    };
    // The carry stays in the processor's own flag from one word of four to the next.
    let ((fours, low), (others, short)) = (low.as_chunks::<4>(), short.as_chunks::<4>());
    for (one, other) in fours.iter().zip(others) {
        words.extend_from_slice(&[0, 1, 2, 3].map(|at| add(one[at], other[at])));
    }
    words.extend(low.iter().zip(short).map(|(one, other)| add(*one, *other)));
    words.extend(high.iter().map(|word| {
        let word_and;
        (word_and, carry) = word.overflowing_add(u64::from(carry));
        word_and
    }));
    if carry {
        words.push(1);
    }

    words
}

/// What is left of `one`, which is as large as `other` at least.
fn difference(one: &[u64], other: &[u64]) -> Vec<u64> {
    let (low, high) = one.split_at(other.len());
    let mut words = Vec::with_capacity(one.len());
    let mut borrow = false;
    words.extend(low.iter().zip(other).map(|(one, other)| {
        let word;
        (word, borrow) = one.borrowing_sub(*other, borrow);
        word
    }));
    words.extend(high.iter().map(|word| {
        let left;
        (left, borrow) = word.overflowing_sub(u64::from(borrow));
        left
    }));

    words
}

/// Moves the bits up by fewer than a word has, and gives those that leave the highest one.
fn raise(words: &mut [u64], shift: u32) -> u64 {
    if shift == 0 {
        return 0;
    }
    let mut below = 0;
    for word in words {
        (*word, below) = ((*word << shift) | below, *word >> (u64::BITS - shift));
    }

    below
}

/// Moves the bits down by fewer than a word has.
fn lower(words: &mut [u64], shift: u32) {
    if shift == 0 {
        return;
    }
    let mut above = 0;
    for word in words.iter_mut().rev() {
        (*word, above) = ((*word >> shift) | above, *word << (u64::BITS - shift));
    }
}

/// Takes the divisor `times` times from the part, which has one word more, and says whether that was too much.
fn take_times(part: &mut [u64], divisor: &[u64], times: u64) -> bool {
    let mut carry = 0;
    let mut borrow = false;
    let (low, high) = part.split_at_mut(divisor.len());
    for (word, digit) in low.iter_mut().zip(divisor) {
        let taken;
        (taken, carry) = digit.carrying_mul(times, carry);
        (*word, borrow) = word.borrowing_sub(taken, borrow);
    }
    let too_much;
    (high[0], too_much) = high[0].borrowing_sub(carry, borrow);

    too_much
}

/// Undoes [`take_times`].
fn give_times(part: &mut [u64], divisor: &[u64], times: u64) {
    let mut carry = 0;
    let (low, high) = part.split_at_mut(divisor.len());
    for (word, digit) in low.iter_mut().zip(divisor) {
        (*word, carry) = digit.carrying_mul_add(times, *word, carry);
    }
    high[0] = high[0].wrapping_add(carry);
}

const fn joined(low: u64, high: u64) -> u128 {
    ((high as u128) << 64) | low as u128
}

const fn halves(both: u128) -> [u64; 2] {
    [both as u64, (both >> 64) as u64]
}

/// The word of the quotient that three words give for a divisor whose two highest words are `low` and `high`, or one more
/// where the divisor has others, with what is left of them once the quotient's part of `high` is taken.
#[inline(always)]
fn guessed([third, second, first]: [u64; 3], low: u64, high: u64) -> (u64, u128) {
    let (mut guess, mut rest) = if first < high {
        divided(first, second, high)
    } else {
        // The quotient's word is the greatest one, and the rest may take more than a word.
        let rest = second.wrapping_add(high);
        if rest < high {
            return (u64::MAX, joined(third, rest));
        }
        (u64::MAX, rest)
    };
    while u128::from(guess) * u128::from(low) > joined(third, rest) {
        guess -= 1;
        let over;
        (rest, over) = rest.overflowing_add(high);
        if over {
            break;
        }
    }

    (guess, joined(third, rest))
}

/// The quotient and what is left of two words, the higher of which is below the divisor.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[expect(clippy::inline_asm_x86_intel_syntax, reason = "it is the syntax Rust reads")]
fn divided(high: u64, low: u64, divisor: u64) -> (u64, u64) {
    let (quotient, rest);
    // SAFETY: the quotient fits in a word, as the higher word is below the divisor.
    unsafe {
        std::arch::asm!(
            "div {}",
            in(reg) divisor,
            inlateout("rax") low => quotient,
            inlateout("rdx") high => rest,
            options(pure, nomem, nostack),
        );
    }

    (quotient, rest)
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn divided(high: u64, low: u64, divisor: u64) -> (u64, u64) {
    let both = u128::from(high) << 64 | u128::from(low);

    ((both / u128::from(divisor)) as u64, (both % u128::from(divisor)) as u64)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test stops on an answer it does not get")]
mod tests {
    use std::str::FromStr;

    use num_bigint::BigInt;

    use super::Whole;

    /// Integers of up to so many words, many of whose words are all zeros or all ones.
    fn integers(most: usize, count: usize) -> Vec<Whole> {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut integer = || {
            let length = next() as usize % (most + 1);
            let word = |random: u64, other: u64| match random % 5 {
                0 => 0,
                1 => u64::MAX,
                2 => 1 << 63,
                _ => other,
            };
            let words = std::iter::repeat_with(|| word(next(), next())).take(length).collect();

            Whole::new(next() % 2 == 0, words)
        };

        std::iter::repeat_with(integer).take(count).collect()
    }

    fn text(whole: &Whole) -> String {
        let sign = if whole.is_below() { "-" } else { "" };

        format!("{sign}{}", String::from_utf8(whole.digits()).unwrap())
    }

    fn theirs(whole: &Whole) -> BigInt {
        BigInt::from_str(&text(whole)).unwrap()
    }

    #[test]
    fn each_answer_is_the_one_num_bigint_gives() {
        for (most, count) in [(3, 90), (9, 50), (90, 24)] {
            let integers = integers(most, count);
            for one in &integers {
                let first = theirs(one);
                assert_eq!(&Whole::read(first.to_string().as_bytes()).unwrap(), one);
                for other in &integers {
                    let second = theirs(other);
                    let (one, other) = (one.lent(), other.lent());
                    assert_eq!(theirs(&one.plus(other)), &first + &second);
                    assert_eq!(theirs(&one.plus(other.negated())), &first - &second);
                    assert_eq!(theirs(&one.times(other)), &first * &second);
                    assert_eq!(one.cmp(&other), first.cmp(&second));
                    if other.is_zero() {
                        assert!(one.over(other).is_none() && one.rest(other).is_none());
                    } else {
                        assert_eq!(theirs(&one.over(other).unwrap()), &first / &second);
                        assert_eq!(theirs(&one.rest(other).unwrap()), &first % &second);
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_integer_is_read_and_written() {
        let digits = "9876543210".repeat(600);
        assert_eq!(text(&Whole::read(digits.as_bytes()).unwrap()), digits);
        assert_eq!(text(&Whole::power_of_ten(45)), format!("1{}", "0".repeat(45)));
        assert_eq!(text(&Whole::read(b"000").unwrap()), "0");
        assert!(["", "-", "1.5", "+1"].iter().all(|text| Whole::read(text.as_bytes()).is_none()));
    }
}
