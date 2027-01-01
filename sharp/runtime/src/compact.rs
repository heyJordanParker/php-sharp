//! Numbers in two words, as compiled code holds those of `Decimal` and `BigInteger`.
//!
//! The first word holds a number of up to 17 digits and how many of them are decimals, and the second one is null. A
//! number of more digits is the text of [`crate::builtin`]'s functions on numbers in the second word, and the first is 0.
//! A function gives its second word, and writes the first where `to` says.

use std::mem::ManuallyDrop;

use crate::builtin;
use crate::decimal::Decimal;
use crate::decimal::Number;
use crate::math::RoundingMode;
use crate::value::Text;

/// The second word of a number that stays its caller's.
type More = Option<ManuallyDrop<Text>>;

/// The bits of the first word that say how many of the digits are decimals.
const SCALE: i64 = 63;

/// The first word where there is no number.
pub const NONE: i64 = i64::MIN;

/// The first word of a number, where its digits fit in it.
#[inline(always)]
fn packed(value: i64, scale: u32) -> Option<i64> {
    let word = value.checked_mul(SCALE + 1)? | i64::from(scale);

    (word != NONE).then_some(word)
}

#[inline(always)]
fn give(word: i64, to: &mut i64) -> Option<Text> {
    *to = word;

    None
}

fn give_number(number: Number, to: &mut i64) -> Option<Text> {
    let word = match &number {
        Number::Few(few) => few.in_a_word().and_then(|(value, scale)| packed(value, scale)),
        Number::Many(..) => None,
    };
    if let Some(word) = word {
        return give(word, to);
    }
    *to = 0;

    Some(Text::of_number(number))
}

/// Gives what a function on texts gave, or that there is no number.
#[cold]
fn give_text(text: Option<Text>, to: &mut i64) -> Option<Text> {
    let Some(text) = text else {
        return give(NONE, to);
    };
    if text.number().is_some() {
        *to = 0;

        return Some(text);
    }
    let number = text.few().map(Number::Few).or_else(|| Number::read(&text));
    if let Some(number) = number {
        return give_number(number, to);
    }
    *to = 0;

    Some(text)
}

/// The number that the first word holds.
#[inline(always)]
fn held(word: i64) -> Decimal {
    Decimal::of_a_word(word >> SCALE.count_ones(), (word & SCALE) as u32)
}

/// [`held`], where the second word is null.
#[inline(always)]
fn few(word: i64, more: &More) -> Option<Decimal> {
    more.is_none().then(|| held(word))
}

#[cold]
fn text(word: i64, more: &More) -> ManuallyDrop<Text> {
    let text = match more {
        Some(text) => Text::clone(text),
        None => Text::of_number(Number::Few(held(word))),
    };

    ManuallyDrop::new(text)
}

/// Calls the function on texts, which are let go of after it.
#[cold]
fn of_text<T>(word: i64, more: &More, of: impl FnOnce(ManuallyDrop<Text>) -> T) -> T {
    let mut text = text(word, more);
    // SAFETY: the function takes no holder of the text, which is let go of after it.
    let given = of(unsafe { std::ptr::read(&raw const text) });
    // SAFETY: nothing reads the text after this.
    unsafe { ManuallyDrop::drop(&mut text) };

    given
}

/// A number that is held somewhere, or that was made of a word or a text.
enum Whole<'number> {
    Held(&'number Number),
    Made(Number),
}

impl Whole<'_> {
    const fn get(&self) -> &Number {
        match self {
            Self::Held(number) => number,
            Self::Made(number) => number,
        }
    }
}

fn whole(word: i64, more: &More) -> Option<Whole<'_>> {
    let Some(text) = more else {
        return Some(Whole::Made(Number::Few(held(word))));
    };
    if let Some(number) = text.number() {
        return Some(Whole::Held(number));
    }

    text.few().map(Number::Few).or_else(|| Number::read(text)).map(Whole::Made)
}

/// Gives what `of` makes of the two numbers, of any size, or that there is no number.
fn of_any(
    one: (i64, &More),
    other: (i64, &More),
    to: &mut i64,
    of: impl FnOnce(&Number, &Number) -> Option<Number>,
) -> Option<Text> {
    let (one, other) = (whole(one.0, one.1), whole(other.0, other.1));
    let made = one.zip(other).and_then(|(one, other)| of(one.get(), other.get()));

    match made {
        Some(number) => give_number(number, to),
        None => give(NONE, to),
    }
}

/// Whether both numbers are in their first word, with as many decimals.
#[inline(always)]
fn are_alike(one: i64, more: &More, other: i64, others: &More) -> bool {
    more.is_none() && others.is_none() && (one ^ other) & SCALE == 0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_new(text: ManuallyDrop<Text>, to: &mut i64) -> Option<Text> {
    match Decimal::read_canonical(&text) {
        Some(few) => give_number(Number::Few(few), to),
        None => give_text(builtin::sharp_number_new(text), to),
    }
}

/// The number of a text that is written as bcmath writes one, or none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_of(text: ManuallyDrop<Text>, to: &mut i64) -> Option<Text> {
    if let Some(few) = Decimal::read_canonical(&text) {
        return give_number(Number::Few(few), to);
    }

    give_text(builtin::sharp_number_of(text), to)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_of_int(value: i64, to: &mut i64) -> Option<Text> {
    match packed(value, 0) {
        Some(word) => give(word, to),
        None => give_number(Number::of(value), to),
    }
}

/// The number in digits.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_written(one: i64, more: More) -> Text {
    match more {
        Some(text) => text.digits(),
        None => held(one).text(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_scale(one: i64, more: More) -> i64 {
    match more {
        Some(text) => builtin::sharp_number_scale(text),
        None => one & SCALE,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_add(
    one: i64,
    more: More,
    other: i64,
    others: More,
    to: &mut i64,
) -> Option<Text> {
    if are_alike(one, &more, other, &others)
        && let Some(sum) = one.checked_add(other & !SCALE)
        && sum != NONE
    {
        return give(sum, to);
    }

    add(one, more, other, others, to)
}

fn add(one: i64, more: More, other: i64, others: More, to: &mut i64) -> Option<Text> {
    if let (Some(first), Some(second)) = (few(one, &more), few(other, &others))
        && let Some(sum) = first.plus(second)
    {
        return give_number(Number::Few(sum), to);
    }

    of_any((one, &more), (other, &others), to, |one, other| Some(one.plus(other)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_sub(
    one: i64,
    more: More,
    other: i64,
    others: More,
    to: &mut i64,
) -> Option<Text> {
    if are_alike(one, &more, other, &others)
        && let Some(rest) = one.checked_sub(other & !SCALE)
        && rest != NONE
    {
        return give(rest, to);
    }

    sub(one, more, other, others, to)
}

fn sub(one: i64, more: More, other: i64, others: More, to: &mut i64) -> Option<Text> {
    if let (Some(first), Some(second)) = (few(one, &more), few(other, &others))
        && let Some(rest) = first.minus(second)
    {
        return give_number(Number::Few(rest), to);
    }

    of_any((one, &more), (other, &others), to, |one, other| Some(one.minus(other)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_mul(
    one: i64,
    more: More,
    other: i64,
    others: More,
    to: &mut i64,
) -> Option<Text> {
    let scale = (one & SCALE) + (other & SCALE);
    if more.is_none()
        && others.is_none()
        && scale < SCALE
        && let Some(product) = (one >> SCALE.count_ones()).checked_mul(other & !SCALE)
        && product != NONE
    {
        return give(product | scale, to);
    }

    mul(one, more, other, others, to)
}

fn mul(one: i64, more: More, other: i64, others: More, to: &mut i64) -> Option<Text> {
    if let (Some(first), Some(second)) = (few(one, &more), few(other, &others))
        && let Some(product) = first.times(second)
    {
        return give_number(Number::Few(product), to);
    }

    of_any((one, &more), (other, &others), to, Number::times)
}

/// None on a divisor of zero.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_div(
    one: i64,
    more: More,
    other: i64,
    others: More,
    scale: i64,
    to: &mut i64,
) -> Option<Text> {
    let Ok(scale) = u32::try_from(scale) else {
        return give_text(
            of_text(one, &more, |one| of_text(other, &others, |other| builtin::sharp_number_div(one, other, scale))),
            to,
        );
    };
    if let (Some(first), Some(second)) = (few(one, &more), few(other, &others))
        && let Some(quotient) = first.over(second, scale)
    {
        return give_number(Number::Few(quotient), to);
    }

    of_any((one, &more), (other, &others), to, |one, other| one.over(other, scale))
}

/// None on a divisor of zero. A `scale` below zero is one the call leaves out.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_mod(
    one: i64,
    more: More,
    other: i64,
    others: More,
    scale: i64,
    to: &mut i64,
) -> Option<Text> {
    if let (Some(first), Some(second)) = (few(one, &more), few(other, &others))
        && (scale < 0 || scale == i64::from(first.scale().max(second.scale())))
        && let Some(rest) = first.rest(second)
    {
        return give_number(Number::Few(rest), to);
    }
    let most = [whole(one, &more), whole(other, &others)].iter().flatten().map(|number| number.get().scale()).max();
    if scale < 0 || most.is_some_and(|most| scale == i64::from(most)) {
        return of_any((one, &more), (other, &others), to, Number::rest);
    }

    give_text(
        of_text(one, &more, |one| of_text(other, &others, |other| builtin::sharp_number_mod(one, other, scale))),
        to,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_pow(
    one: i64,
    more: More,
    exponent: i64,
    scale: i64,
    to: &mut i64,
) -> Option<Text> {
    give_text(of_text(one, &more, |one| builtin::sharp_number_pow(one, exponent, scale)), to)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_round(
    one: i64,
    more: More,
    precision: i64,
    rounding: i64,
    to: &mut i64,
) -> Option<Text> {
    if more.is_none() && precision == one & SCALE {
        return give(one, to);
    }
    if let (Some(value), Ok(scale)) = (few(one, &more), u32::try_from(precision))
        && let Some(rounded) = value.round(scale, RoundingMode::of(rounding))
    {
        return give_number(Number::Few(rounded), to);
    }

    give_text(of_text(one, &more, |one| builtin::sharp_number_round(one, precision, rounding)), to)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compact_compare(one: i64, more: More, other: i64, others: More) -> i64 {
    if are_alike(one, &more, other, &others) {
        return one.cmp(&other) as i64;
    }

    compare(one, more, other, others)
}

fn compare(one: i64, more: More, other: i64, others: More) -> i64 {
    if let (Some(first), Some(second)) = (few(one, &more), few(other, &others))
        && let Some(order) = first.order(second)
    {
        return order as i64;
    }

    let order = whole(one, &more).zip(whole(other, &others)).map(|(one, other)| one.get().order(other.get()));

    order.map_or(0, |order| order as i64)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test stops on an answer it does not get")]
mod tests {
    use std::mem::ManuallyDrop;

    use super::NONE;
    use super::sharp_number_compact_add;
    use super::sharp_number_compact_compare;
    use super::sharp_number_compact_div;
    use super::sharp_number_compact_mod;
    use super::sharp_number_compact_mul;
    use super::sharp_number_compact_new;
    use super::sharp_number_compact_round;
    use super::sharp_number_compact_sub;
    use super::sharp_number_compact_written;
    use crate::builtin;
    use crate::value::Text;

    const NUMBERS: [&str; 14] = [
        "0",
        "1.50",
        "-0.005",
        "12",
        "-99999999999999999.9",
        "144115188075855871",
        "144115188075855872",
        "-144115188075855871",
        "-144115188075855872",
        "9223372036854775807",
        "-9223372036854775808",
        "0.1234567890123456789",
        "99999999999999999999999999999999999999.99",
        "-170141183460469231731687303715884105728",
    ];

    fn number(text: &str) -> (i64, Option<Text>) {
        let text = Text::of(text.as_bytes());
        let mut word = 0;
        let more = sharp_number_compact_new(ManuallyDrop::new(text.clone()), &mut word);
        drop(text);

        (word, more)
    }

    fn lent(text: Option<&Text>) -> Option<ManuallyDrop<Text>> {
        // SAFETY: the text outlives the call it is lent to.
        unsafe { text.map(|text| std::ptr::read(std::ptr::from_ref(text).cast())) }
    }

    fn written(word: i64, more: Option<&Text>) -> Vec<u8> {
        if word == NONE { b"none".to_vec() } else { sharp_number_compact_written(word, lent(more)).to_vec() }
    }

    #[test]
    fn each_answer_is_the_one_of_the_texts() {
        for one in NUMBERS {
            let (first, more) = number(one);
            assert_eq!(written(first, more.as_ref()), one.as_bytes());
            let mut to = 0;
            for digits in [0, 1, 4] {
                for mode in 0..8 {
                    let found = sharp_number_compact_round(first, lent(more.as_ref()), digits, mode, &mut to);
                    let text = ManuallyDrop::new(Text::of(one.as_bytes()));
                    let told = builtin::sharp_number_round(text, digits, mode).unwrap();
                    assert_eq!(written(to, found.as_ref()), &*told.digits(), "{one} to {digits}");
                }
            }
            for other in NUMBERS {
                let (second, others) = number(other);
                let texts = || [one, other].map(|text| ManuallyDrop::new(Text::of(text.as_bytes())));
                let told = |text: Option<Text>| text.map_or(b"none".to_vec(), |text| text.digits().to_vec());
                let found =
                    sharp_number_compact_add(first, lent(more.as_ref()), second, lent(others.as_ref()), &mut to);
                let [left, right] = texts();
                assert_eq!(
                    written(to, found.as_ref()),
                    told(builtin::sharp_number_add(left, right)),
                    "{one} + {other}"
                );
                let found =
                    sharp_number_compact_sub(first, lent(more.as_ref()), second, lent(others.as_ref()), &mut to);
                let [left, right] = texts();
                assert_eq!(
                    written(to, found.as_ref()),
                    told(builtin::sharp_number_sub(left, right)),
                    "{one} - {other}"
                );
                let found =
                    sharp_number_compact_mul(first, lent(more.as_ref()), second, lent(others.as_ref()), &mut to);
                let [left, right] = texts();
                assert_eq!(
                    written(to, found.as_ref()),
                    told(builtin::sharp_number_mul(left, right)),
                    "{one} * {other}"
                );
                let found =
                    sharp_number_compact_div(first, lent(more.as_ref()), second, lent(others.as_ref()), 3, &mut to);
                let [left, right] = texts();
                assert_eq!(
                    written(to, found.as_ref()),
                    told(builtin::sharp_number_div(left, right, 3)),
                    "{one} / {other}"
                );
                let found =
                    sharp_number_compact_mod(first, lent(more.as_ref()), second, lent(others.as_ref()), -1, &mut to);
                let [left, right] = texts();
                assert_eq!(
                    written(to, found.as_ref()),
                    told(builtin::sharp_number_mod(left, right, -1)),
                    "{one} % {other}"
                );
                let [left, right] = texts();
                assert_eq!(
                    sharp_number_compact_compare(first, lent(more.as_ref()), second, lent(others.as_ref())),
                    builtin::sharp_number_compare(left, right),
                    "{one} against {other}"
                );
            }
        }
    }
}
