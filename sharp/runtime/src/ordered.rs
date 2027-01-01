//! Sorts the values of a `List` by an order the program gives. Two values the order holds for equal keep their places.
//!
//! Values with an `int` or a `float` as their key go through a radix sort, which compares nothing. Every other order is
//! a function of the program, which a merge sort asks. That one takes each step by picking an address and not by a
//! branch, as Rust's own sort does, because a processor guesses every second branch of a sort wrong. Rust's own ends the
//! process for an order that contradicts itself, such as one of `float`s with a `NaN`, and this one gives some order.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the operations of a step of a sort are safe for one reason")]

use std::ffi::c_void;
use std::hint::select_unpredictable;
use std::mem::ManuallyDrop;
use std::mem::MaybeUninit;
use std::ops::Range;
use std::ptr;

use crate::value::FieldList;
use crate::value::Held;
use crate::value::List;
use crate::value::Reference;

/// What the program's order gives for two values: more than 0 where the second belongs before the first.
pub type Order = unsafe extern "C" fn(context: *mut c_void, first: *const c_void, second: *const c_void) -> i64;

/// Sorts `values`. `after` says whether its first argument belongs after its second.
#[inline(always)]
fn merge_sort<T>(values: &mut [T], after: impl Fn(&T, &T) -> bool) {
    let length = values.len();
    if length < 2 || is_run(values, &after) {
        return;
    }
    let mut spare: Vec<MaybeUninit<T>> = Vec::with_capacity(length);
    let (held, spare) = (values.as_mut_ptr(), spare.as_mut_ptr().cast::<T>());
    // What a processor holds close is sorted whole before the next, so the first rounds read little from far away.
    for start in (0..length).step_by(CHUNK) {
        let end = length.min(start + CHUNK);
        for few in (start..end).step_by(FEW) {
            // SAFETY: the values are there, and `spare` has room for as many.
            unsafe { sort_few(held.add(few), FEW.min(end - few), spare.add(few), &after) };
        }
        let mut width = FEW;
        while width < CHUNK {
            // SAFETY: each two rounds bring the values back to `held`, and CHUNK is a power of 4 times FEW.
            unsafe {
                merge_all(held, spare, start, end, width, &after);
                merge_all(spare, held, start, end, width * 2, &after);
            }
            width *= 4;
        }
    }
    let (mut from, mut to, mut width) = (held, spare, CHUNK);
    while width < length {
        // SAFETY: each part of `width` values is sorted, and both have room for all.
        unsafe { merge_all(from, to, 0, length, width, &after) };
        std::mem::swap(&mut from, &mut to);
        width *= 2;
    }
    if from != held {
        // SAFETY: the last round wrote every value to `spare`, whose room is not `values`'.
        unsafe { ptr::copy_nonoverlapping(from, held, length) };
    }
}

/// How many values are sorted with no merge, and how many are before the merges go over all of them.
const FEW: usize = 8;
const CHUNK: usize = FEW << 10;

/// Whether the values are in order, once they are turned around where each belongs after the next.
#[inline(always)]
fn is_run<T>(values: &mut [T], after: &impl Fn(&T, &T) -> bool) -> bool {
    let [first, second, ..] = values else {
        return true;
    };
    let falls = after(first, second);
    if values.array_windows().skip(1).any(|[one, next]| after(one, next) != falls) {
        return false;
    }
    if falls {
        values.reverse();
    }

    true
}

/// Merges each two parts of `width` values between `start` and `end`, from `from` to the same places at `to`.
///
/// # Safety
///
/// Each part is sorted, and `to` has room elsewhere.
#[inline(always)]
unsafe fn merge_all<T>(
    from: *const T,
    to: *mut T,
    start: usize,
    end: usize,
    width: usize,
    after: &impl Fn(&T, &T) -> bool,
) {
    for first in (start..end).step_by(width * 2) {
        let middle = end.min(first + width);
        let last = end.min(first + width * 2);
        // SAFETY: the caller's contract above.
        unsafe { merge(from.add(first), middle - first, last - middle, to.add(first), after) };
    }
}

/// Sorts the `length` values at `values` in place, [`FEW`] of them or less.
///
/// # Safety
///
/// There are as many values, and `spare` has room for them elsewhere.
#[inline(always)]
unsafe fn sort_few<T>(values: *mut T, length: usize, spare: *mut T, after: &impl Fn(&T, &T) -> bool) {
    if length == FEW {
        // SAFETY: the caller's contract above.
        unsafe {
            sort_four(values, spare, after);
            sort_four(values.add(4), spare.add(4), after);
            merge(spare, 4, 4, values, after);
        }
        return;
    }
    for next in 1..length {
        // SAFETY: every index is below `length`. The value taken out is written back at the place it leaves free, and
        // `after` does not unwind.
        unsafe {
            let taken = ManuallyDrop::new(ptr::read(values.add(next)));
            let mut free = next;
            while free > 0 && after(&*values.add(free - 1), &taken) {
                ptr::copy_nonoverlapping(values.add(free - 1), values.add(free), 1);
                free -= 1;
            }
            ptr::copy_nonoverlapping(&raw const *taken, values.add(free), 1);
        }
    }
}

/// Writes the four values at `from` to `to` in their order. Whatever the order says, it writes each of them once.
///
/// # Safety
///
/// `from` holds four values, and `to` has room for them elsewhere.
#[inline(always)]
unsafe fn sort_four<T>(from: *const T, to: *mut T, after: &impl Fn(&T, &T) -> bool) {
    // SAFETY: every place is one of the four.
    unsafe {
        let one = after(&*from, &*from.add(1));
        let two = after(&*from.add(2), &*from.add(3));
        let [low, high] = [from.add(usize::from(one)), from.add(usize::from(!one))];
        let [other_low, other_high] = [from.add(2 + usize::from(two)), from.add(2 + usize::from(!two))];
        let lows = after(&*low, &*other_low);
        let highs = after(&*high, &*other_high);
        let least = select_unpredictable(lows, other_low, low);
        let most = select_unpredictable(highs, high, other_high);
        let left = select_unpredictable(lows, low, select_unpredictable(highs, other_low, high));
        let right = select_unpredictable(highs, other_high, select_unpredictable(lows, high, other_low));
        let turned = after(&*left, &*right);
        ptr::copy_nonoverlapping(least, to, 1);
        ptr::copy_nonoverlapping(select_unpredictable(turned, right, left), to.add(1), 1);
        ptr::copy_nonoverlapping(select_unpredictable(turned, left, right), to.add(2), 1);
        ptr::copy_nonoverlapping(most, to.add(3), 1);
    }
}

/// Writes the sorted values of two parts, which lie one after the other at `from`, to `to` in their order. It goes from
/// both ends at once as long as neither part can run out.
///
/// # Safety
///
/// `from` holds `left` values and then `right`, and `to` has room for all of them elsewhere.
#[inline(always)]
unsafe fn merge<T>(from: *const T, left: usize, right: usize, to: *mut T, after: &impl Fn(&T, &T) -> bool) {
    let (steps, length) = (left.min(right), left + right);
    // SAFETY: a part gives at most one value a step to each end, and has as many as there are steps. So every read is of
    // a value of its part, whatever the order says.
    unsafe {
        let (mut low, mut high) = (from, from.add(left));
        let (mut low_end, mut high_end) = (from.add(left).wrapping_sub(1), from.add(length).wrapping_sub(1));
        for step in 0..steps {
            let takes_high = after(&*low, &*high);
            ptr::copy_nonoverlapping(select_unpredictable(takes_high, high, low), to.add(step), 1);
            high = high.add(usize::from(takes_high));
            low = low.add(usize::from(!takes_high));

            let takes_low = after(&*low_end, &*high_end);
            let taken = select_unpredictable(takes_low, low_end, high_end);
            ptr::copy_nonoverlapping(taken, to.add(length - 1 - step), 1);
            low_end = low_end.wrapping_sub(usize::from(takes_low));
            high_end = high_end.wrapping_sub(usize::from(!takes_low));
        }
        let (low_end, high_end) = (low_end.wrapping_add(1), high_end.wrapping_add(1));
        // The ends pass each other only for an order that contradicts itself, which would write a value twice.
        if low > low_end || high > high_end {
            merge_rest([from, from.add(left)], [from.add(left), from.add(length)], to, after);
        } else {
            merge_rest([low, high], [low_end, high_end], to.add(steps), after);
        }
    }
}

/// Merges the values from each start to its end one at a time, which writes each once whatever the order says.
///
/// # Safety
///
/// As [`merge`]'s.
#[inline(always)]
unsafe fn merge_rest<T>(
    [mut low, mut high]: [*const T; 2],
    [low_end, high_end]: [*const T; 2],
    mut to: *mut T,
    after: &impl Fn(&T, &T) -> bool,
) {
    // SAFETY: each part gives its values in turn until it has no more.
    unsafe {
        while low < low_end && high < high_end {
            let takes_high = after(&*low, &*high);
            ptr::copy_nonoverlapping(select_unpredictable(takes_high, high, low), to, 1);
            high = high.add(usize::from(takes_high));
            low = low.add(usize::from(!takes_high));
            to = to.add(1);
        }
        let lows = low_end.offset_from_unsigned(low);
        ptr::copy_nonoverlapping(low, to, lows);
        ptr::copy_nonoverlapping(high, to.add(lows), high_end.offset_from_unsigned(high));
    }
}

/// A key of a radix sort: a number whose unsigned order is that of the value it was made from.
pub(crate) trait Ranked: Copy {
    fn rank(self) -> u64;

    /// The word that holds a number of the rank.
    fn of_rank(rank: u64) -> u64;

    /// The word that holds the number.
    fn word(self) -> u64;
}

impl Ranked for i64 {
    fn rank(self) -> u64 {
        self.cast_unsigned() ^ (1 << 63)
    }

    fn of_rank(rank: u64) -> u64 {
        rank ^ (1 << 63)
    }

    fn word(self) -> u64 {
        self.cast_unsigned()
    }
}

impl Ranked for f64 {
    #[expect(clippy::float_arithmetic, reason = "it gives both zeros one sign")]
    fn rank(self) -> u64 {
        // Both zeros are equal.
        let bits = (self + 0.0).to_bits();

        if bits >> 63 == 1 { !bits } else { bits | (1 << 63) }
    }

    fn of_rank(rank: u64) -> u64 {
        if rank >> 63 == 1 { rank ^ (1 << 63) } else { !rank }
    }

    fn word(self) -> u64 {
        self.to_bits()
    }
}

/// The places of `keys` in the order of the keys, or the last one first where `descending` is set. Equal keys keep their
/// order.
pub(crate) fn places<K>(keys: &[K], descending: bool) -> Vec<usize>
where
    K: Ranked,
{
    let turned = if descending { u64::MAX } else { 0 };
    let rank = |at: usize| keys[at].rank() ^ turned;
    let (least, most) =
        (0..keys.len()).map(rank).fold((u64::MAX, 0), |(least, most), rank| (least.min(rank), most.max(rank)));
    // Keys that are near each other leave room for the place in the same number, which takes half of what two take.
    let bits = u64::BITS - keys.len().leading_zeros();
    if most.saturating_sub(least).leading_zeros() >= bits {
        let places = by_rank(keys.len(), (1 << bits) - 1, |at| ((rank(at) - least) << bits) | at as u64);

        return places.into_iter().map(|entry| (entry & ((1 << bits) - 1)) as usize).collect();
    }

    by_rank(keys.len(), 0, |at| (rank(at), at as u64)).into_iter().map(|(_, at)| at as usize).collect()
}

/// What a radix sort moves: a rank, with what it is of or alone.
trait Entry: Copy + Default {
    fn rank(self) -> u64;
}

impl Entry for u64 {
    fn rank(self) -> u64 {
        self
    }
}

impl Entry for (u64, u64) {
    fn rank(self) -> u64 {
        self.0
    }
}

/// The most entries that a processor holds close.
const CLOSE: usize = 1 << 15;

/// The bits of a rank that a round looks at, the most first. A round over fewer entries looks at fewer.
const DIGITS: [u32; 3] = [DIGIT, 8, 6];
const DIGIT: u32 = 11;

/// The `count` entries `entry` gives, in the order of their ranks without the lowest bits that `place` has. Entries of one
/// rank keep their order, so these bits may hold where each stood.
///
/// Many entries first go to their part of the result by the highest bits, and then each part is sorted alone. So a part
/// stays close to the processor, and the sort takes little more room than what it gives.
fn by_rank<E>(count: usize, place: u64, entry: impl Fn(usize) -> E) -> Vec<E>
where
    E: Entry,
{
    let first = if count == 0 { 0 } else { entry(0).rank() };
    let (mut differ, mut before, mut sorted) = (0, first, true);
    for at in 0..count {
        let rank = entry(at).rank();
        differ |= rank ^ first;
        sorted &= before <= rank;
        before = rank;
    }
    differ &= !place;
    if sorted || count <= CLOSE {
        let mut entries: Vec<E> = (0..count).map(entry).collect();
        if !sorted {
            sort_close(&mut entries, &mut Vec::new(), differ);
        }

        return entries;
    }
    let shift = (u64::BITS - differ.leading_zeros()).saturating_sub(DIGIT);
    let place = |entry: E| (entry.rank() >> shift) as usize & ((1 << DIGIT) - 1);
    let mut ends = vec![0usize; 1 << DIGIT];
    for at in 0..count {
        ends[place(entry(at))] += 1;
    }
    let mut next = 0;
    for end in &mut ends {
        next += std::mem::replace(end, next);
    }
    let mut entries = vec![E::default(); count];
    for at in 0..count {
        let entry = entry(at);
        let end = &mut ends[place(entry)];
        entries[*end] = entry;
        *end += 1;
    }
    let (mut start, mut spare) = (0, Vec::new());
    for end in ends {
        if shift > 0 {
            sort_close(&mut entries[start..end], &mut spare, differ & ((1 << shift) - 1));
        }
        start = end;
    }

    entries
}

/// Sorts the entries in place, whose ranks differ in no bit but those of `differ`: by a round for each digit of these,
/// the lowest first, or by comparing them where that takes fewer steps.
fn sort_close<E>(entries: &mut [E], spare: &mut Vec<E>, differ: u64)
where
    E: Entry,
{
    let length = entries.len();
    if differ == 0 || length < 2 {
        return;
    }
    let first = differ.trailing_zeros();
    let bits = u64::BITS - differ.leading_zeros() - first;
    let steps = |digit: u32| bits.div_ceil(digit) as usize * (10 * length + (3 << digit));
    let digit = DIGITS.into_iter().min_by_key(|&digit| steps(digit)).unwrap_or(DIGIT);
    if steps(digit) > 8 * length * length.ilog2() as usize {
        entries.sort_by_key(|entry| entry.rank());
        return;
    }
    if spare.len() < length {
        spare.resize(length, E::default());
    }
    let round = match digit {
        6 => by_digit::<E, { 1 << 6 }>,
        8 => by_digit::<E, { 1 << 8 }>,
        _ => by_digit::<E, { 1 << DIGIT }>,
    };
    let (mut from, mut to) = (&mut *entries, &mut spare[..length]);
    let mut turned = false;
    for shift in (first..first + bits).step_by(digit as usize) {
        round(from, to, shift);
        std::mem::swap(&mut from, &mut to);
        turned = !turned;
    }
    if turned {
        to.copy_from_slice(from);
    }
}

/// Writes the entries to `to`, in the order of the digit of their ranks that starts at the bit `shift` and has `VALUES`
/// values.
fn by_digit<E, const VALUES: usize>(from: &[E], to: &mut [E], shift: u32)
where
    E: Entry,
{
    let place = |entry: E| (entry.rank() >> shift) as usize % VALUES;
    let mut ends = [0u32; VALUES];
    for entry in from {
        ends[place(*entry)] += 1;
    }
    let mut next = 0;
    for end in &mut ends {
        next += std::mem::replace(end, next);
    }
    for entry in from {
        let end = &mut ends[place(*entry)];
        to[*end as usize] = *entry;
        *end += 1;
    }
}

/// The most `int`s that are sorted where they are, each by itself.
pub(crate) const SHORT: usize = 16;

/// Sorts a few `int`s in place, each by itself.
pub(crate) fn sort_short(values: &mut [i64], descending: bool) {
    // The order of the complements is the other way around.
    let turned = if descending { -1 } else { 0 };
    for next in 1..values.len() {
        let taken = values[next];
        let mut free = next;
        while free > 0 && values[free - 1] ^ turned > taken ^ turned {
            values[free] = values[free - 1];
            free -= 1;
        }
        values[free] = taken;
    }
}

/// The words of `values` in the order of `keys`, one each.
pub(crate) fn words_by<K>(values: &[i64], keys: &[K], descending: bool) -> Vec<i64>
where
    K: Ranked,
{
    let turned = if descending { u64::MAX } else { 0 };
    // A zero below none is the one number that its rank doesn't say.
    let is_said = |(value, key): (&i64, &K)| {
        let word = key.word();

        value.cast_unsigned() == word && K::of_rank(key.rank()) == word
    };
    if values.iter().zip(keys).all(is_said) {
        let ranks = by_rank(keys.len(), 0, |at| keys[at].rank() ^ turned);

        return ranks.into_iter().map(|rank| K::of_rank(rank ^ turned).cast_signed()).collect();
    }
    let entries = by_rank(keys.len(), 0, |at| (keys[at].rank() ^ turned, values[at].cast_unsigned()));

    entries.into_iter().map(|(_, value)| value.cast_signed()).collect()
}

/// Whether the difference of each two of some `int`s is an `int`, too: of those at `column` in rows of `width`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_ints_are_near(rows: ManuallyDrop<List<i64>>, column: usize, width: usize) -> bool {
    let values = rows.iter().skip(column).step_by(width);
    let (least, most) = values.fold((0i64, 0i64), |(least, most), &value| (least.min(value), most.max(value)));

    most.checked_sub(least).is_some()
}

/// The functions that give a `List` in the order of a function of the program. Compiled code takes in a copy for
/// each `order` it names, and writes the order's code into it.
macro_rules! sorted_with {
    ($($name:ident $element:ty;)*) => { $(
        /// # Safety
        ///
        /// `order` takes `context` and two values as the list holds them, and unwinds from none.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            mut values: List<$element>,
            context: *mut c_void,
            order: Order,
        ) -> List<$element> {
            values.change(|values| {
                merge_sort(values, |first, second| {
                    // SAFETY: the caller's contract above.
                    unsafe { order(context, ptr::from_ref(first).cast(), ptr::from_ref(second).cast()) > 0 }
                });
            });

            values
        }
    )* };
}

sorted_with! {
    sharp_list_sorted_with_words i64;
    sharp_list_sorted_with_bytes bool;
    sharp_list_sorted_with_references Reference;
    sharp_list_sorted_with_mixed Held;
}

/// The places of the values that `numbers` holds `width` `int`s for, each after the other's, in the order of these.
/// `order` says it for the places of two with the same.
///
/// # Safety
///
/// `order` takes `context` and two places, and unwinds from none.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_ranked(
    numbers: List<i64>,
    context: *mut c_void,
    order: Order,
    width: usize,
) -> List<i64> {
    let rank = |place: u64, column: usize| numbers[place as usize * width + column].rank();
    let mut ranks = by_rank(numbers.len() / width, 0, |place| (rank(place as u64, 0), place as u64));
    settle(&mut ranks, &mut Vec::new(), &rank, 1..width, &|one, other| {
        // SAFETY: the caller's contract above.
        unsafe { order(context, ptr::from_ref(one).cast(), ptr::from_ref(other).cast()) > 0 }
    });

    List::new(ranks.into_iter().map(|(_, place)| place.cast_signed()).collect())
}

/// Sorts the entries of each one rank by the ranks in the first of the columns, then by those in the rest, and at last by
/// `after` for two of their places.
fn settle(
    entries: &mut [(u64, u64)],
    spare: &mut Vec<(u64, u64)>,
    rank: &impl Fn(u64, usize) -> u64,
    columns: Range<usize>,
    after: &impl Fn(&u64, &u64) -> bool,
) {
    for equal in entries.chunk_by_mut(|one, other| one.0 == other.0).filter(|equal| equal.len() > 1) {
        if columns.is_empty() {
            merge_sort(equal, |one, other| after(&one.1, &other.1));
            continue;
        }
        let first = rank(equal[0].1, columns.start);
        let mut differ = 0;
        for entry in &mut *equal {
            entry.0 = rank(entry.1, columns.start);
            differ |= entry.0 ^ first;
        }
        sort_close(equal, spare, differ);
        settle(equal, spare, rank, columns.start + 1..columns.end, after);
    }
}

/// As [`sharp_list_sorted_with_words`], for a list of the fields of objects.
///
/// # Safety
///
/// As above.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_sorted_with_fields(
    values: FieldList,
    context: *mut c_void,
    order: Order,
) -> FieldList {
    let mut places = values.places();
    let first = places.first().copied();
    merge_sort(&mut places, |one, other| {
        // SAFETY: the caller's contract above.
        unsafe { order(context, one.cast(), other.cast()) > 0 }
    });
    let size = values.size();
    // SAFETY: each place is of an element of the one list, and the first of them is where it starts.
    let word = |place: *const u64| first.map_or(0, |first| unsafe { place.offset_from_unsigned(first) });
    // A processor divides by a number the code names in a fraction of the time.
    let index = |place| match size {
        1 => word(place),
        2 => word(place) / 2,
        3 => word(place) / 3,
        4 => word(place) / 4,
        _ => word(place) / size,
    };
    let order = places.into_iter().map(index).collect();

    values.ordered(order)
}

#[cfg(test)]
mod tests {
    use super::by_rank;
    use super::merge_sort;
    use super::places;
    use super::words_by;

    /// Numbers that repeat, as xorshift gives them.
    fn numbers(count: usize, most: u64) -> Vec<u64> {
        let mut state = 88_172_645_463_325_252_u64;

        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state % most
            })
            .collect()
    }

    #[test]
    fn a_merge_sort_keeps_equal_values_in_their_places() {
        for count in (0..100).chain([1000, 4097, 8192, 40_000]) {
            let values: Vec<(u64, usize)> = numbers(count, 20).into_iter().zip(0..).collect();
            let mut sorted = values.clone();
            merge_sort(&mut sorted, |first, second| first.0 > second.0);
            let mut expected = values;
            expected.sort_by_key(|value| value.0);
            assert_eq!(sorted, expected, "{count} values");
        }
    }

    #[test]
    fn a_merge_sort_loses_no_value_to_an_order_that_contradicts_itself() {
        let mut values: Vec<Box<u64>> = numbers(1000, u64::MAX).into_iter().map(Box::new).collect();
        let mut expected: Vec<u64> = values.iter().map(|value| **value).collect();
        merge_sort(&mut values, |first, second| (**first ^ **second) % 3 == 1);
        let mut kept: Vec<u64> = values.iter().map(|value| **value).collect();
        expected.sort_unstable();
        kept.sort_unstable();
        assert_eq!(kept, expected);
    }

    #[test]
    fn a_radix_sort_orders_as_a_comparison_does() {
        for (count, most) in [(5000, 2), (5000, 1 << 12), (100_000, 3), (100_000, 1 << 20), (100_000, u64::MAX)] {
            let values: Vec<(u64, u64)> = numbers(count, most).into_iter().zip(0..).collect();
            let mut expected = values.clone();
            expected.sort_by_key(|value| value.0);
            assert_eq!(by_rank(count, 0, |at| values[at]), expected);
        }
    }

    #[test]
    fn near_keys_sort_as_far_ones_do() {
        for (count, most) in [(0, 2), (1, 2), (5000, 2), (100_000, 1000), (100_000, 1 << 47), (70_000, u64::MAX)] {
            let keys: Vec<i64> = numbers(count, most).into_iter().map(u64::cast_signed).collect();
            let mut expected: Vec<usize> = (0..count).collect();
            expected.sort_by_key(|at| keys[*at]);
            assert_eq!(places(&keys, false), expected);
            expected.sort_by_key(|at| (std::cmp::Reverse(keys[*at]), *at));
            assert_eq!(places(&keys, true), expected);
        }
    }

    #[test]
    fn floats_sort_by_themselves() {
        for last in [1.5, -0.0] {
            let mut keys: Vec<f64> = numbers(1000, 100).into_iter().map(|number| number as f64 - 50.0).collect();
            keys.push(last);
            let words: Vec<i64> = keys.iter().map(|key| key.to_bits().cast_signed()).collect();
            for descending in [false, true] {
                let expected: Vec<i64> = places(&keys, descending).into_iter().map(|at| words[at]).collect();
                assert_eq!(words_by(&words, &keys, descending), expected);
            }
        }
    }

    #[test]
    fn floats_rank_as_they_compare() {
        let mut keys: Vec<f64> = numbers(1000, 100).into_iter().map(|number| number as f64 - 50.0).collect();
        keys.extend([-0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY]);
        let places = places(&keys, false);
        let mut expected: Vec<usize> = (0..keys.len()).collect();
        expected.sort_by(|one, other| keys[*one].total_cmp(&(keys[*other] + 0.0)));
        expected.sort_by(|one, other| keys[*one].partial_cmp(&keys[*other]).expect("no key is a NaN"));
        assert!(places.iter().zip(&expected).all(|(one, other)| keys[*one] == keys[*other]));
        assert_eq!(places.iter().position(|at| *at == 1000).map(|at| places[at + 1]), Some(1001));
    }
}
