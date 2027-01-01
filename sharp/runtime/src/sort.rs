//! ext/standard/array.c's sorts, with Zend/zend_sort.c's algorithm and ext/standard/strnatcmp.c's order.
//!
//! The algorithm is PHP's own, step for step: values that compare in a circle, as `"10"`, `"9a"` and `9` do, end in the
//! order it happens to leave them.

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::Warn;
use crate::array::Callback;
use crate::ctype;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::number;
use crate::value::Key;

pub const SORT_REGULAR: i64 = 0;
pub const SORT_NUMERIC: i64 = 1;
pub const SORT_STRING: i64 = 2;
pub const SORT_LOCALE_STRING: i64 = 5;
pub const SORT_NATURAL: i64 = 6;
pub const SORT_FLAG_CASE: i64 = 8;

/// PHP's `sort`.
pub fn sort(array: &mut Array, flags: i64, warn: &mut Warn<'_>) {
    renumber(array, |one, two| data(flags, one, two, warn));
}

/// PHP's `rsort`.
pub fn rsort(array: &mut Array, flags: i64, warn: &mut Warn<'_>) {
    renumber(array, |one, two| data(flags, one, two, warn).reverse());
}

/// PHP's `asort`.
pub fn asort(array: &mut Array, flags: i64, warn: &mut Warn<'_>) {
    reorder(array, |one, two| data(flags, &one.1, &two.1, warn));
}

/// PHP's `arsort`.
pub fn arsort(array: &mut Array, flags: i64, warn: &mut Warn<'_>) {
    reorder(array, |one, two| data(flags, &one.1, &two.1, warn).reverse());
}

/// PHP's `ksort`.
pub fn ksort(array: &mut Array, flags: i64, warn: &mut Warn<'_>) {
    reorder(array, |one, two| keys(flags, &one.0, &two.0, warn));
}

/// PHP's `krsort`.
pub fn krsort(array: &mut Array, flags: i64, warn: &mut Warn<'_>) {
    reorder(array, |one, two| keys(flags, &one.0, &two.0, warn).reverse());
}

/// PHP's `usort`.
pub fn usort(array: &mut Array, callback: &mut Callback<'_>) {
    renumber(array, |one, two| answered(callback, one, two));
}

/// PHP's `uasort`.
pub fn uasort(array: &mut Array, callback: &mut Callback<'_>) {
    reorder(array, |one, two| answered(callback, &one.1, &two.1));
}

/// PHP's `uksort`.
pub fn uksort(array: &mut Array, callback: &mut Callback<'_>) {
    reorder(array, |one, two| answered(callback, &key_value(&one.0), &key_value(&two.0)));
}

fn key_value(key: &Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(*word),
        Key::Text(text) => Mixed::String(text.clone()),
        Key::Object(object) => Mixed::Object(object.clone()),
    }
}

/// What a comparison function says of two values. A `false` asks it again with the two swapped, as PHP does.
pub(crate) fn answered(callback: &mut Callback<'_>, one: &Mixed, two: &Mixed) -> Ordering {
    let answer = callback(&[one.clone(), two.clone()]);
    if matches!(answer, Mixed::Bool(false)) {
        return long(&callback(&[two.clone(), one.clone()])).cmp(&0).reverse();
    }

    long(&answer).cmp(&0)
}

/// PHP's `(int)` of what a comparison function returns.
pub(crate) fn long(value: &Mixed) -> i64 {
    match value {
        Mixed::Null => 0,
        Mixed::Bool(value) => i64::from(*value),
        Mixed::Int(value) => *value,
        Mixed::Float(value) => *value as i64,
        Mixed::String(_) => double(value) as i64,
        Mixed::Array(array) => i64::from(!array.is_empty()),
        Mixed::Map(table) | Mixed::Set(table) => i64::from(!table.is_empty()),
        Mixed::Object(_) => 1,
        Mixed::Resource(resource) => resource.id(),
    }
}

type Entry = (Key, Mixed);

/// Sorts the items, those that compare the same in the order they were. Each carries its place beside it.
fn sorted<T>(items: impl Iterator<Item = T>, mut compare: impl FnMut(&T, &T) -> Ordering) -> Vec<(u32, T)> {
    let mut placed: Vec<(u32, T)> = (0..).zip(items).collect();
    zend_sort(&mut placed, &mut |one: &(u32, T), two: &(u32, T)| {
        compare(&one.1, &two.1).then_with(|| one.0.cmp(&two.0)) == Ordering::Greater
    });

    placed
}

/// Sorts into a list, which loses the keys.
fn renumber(array: &mut Array, compare: impl FnMut(&Mixed, &Mixed) -> Ordering) {
    let values: Vec<Mixed> = match array.as_list() {
        Some(values) => sorted(values.iter().cloned(), compare).into_iter().map(|(_, value)| value).collect(),
        None => sorted(array.iter().map(|(_, value)| value), compare).into_iter().map(|(_, value)| value).collect(),
    };
    drop(std::mem::replace(array, if values.is_empty() { Array::emptied() } else { Array::from(values) }));
}

/// Sorts the entries under their own keys.
fn reorder(array: &mut Array, compare: impl FnMut(&Entry, &Entry) -> Ordering) {
    let next = array.next_key();
    let mut reordered = Array::new();
    for (_, (key, value)) in sorted(array.iter(), compare) {
        reordered.insert(key, value);
    }
    if let Some(next) = next {
        reordered.keep_next_key(next);
    }
    drop(std::mem::replace(array, reordered));
}

/// How two values compare under `flags`.
fn data(flags: i64, one: &Mixed, two: &Mixed, warn: &mut Warn<'_>) -> Ordering {
    // Two ints are the sort most arrays take.
    if flags == SORT_REGULAR
        && let (Mixed::Int(one), Mixed::Int(two)) = (one, two)
    {
        return one.cmp(two);
    }
    let case = flags & SORT_FLAG_CASE != 0;
    match flags & !SORT_FLAG_CASE {
        SORT_NUMERIC => double(one).partial_cmp(&double(two)).unwrap_or(Ordering::Greater),
        SORT_STRING => bytes(&text(one, warn), &text(two, warn), case),
        SORT_NATURAL => natural(&text(one, warn), &text(two, warn), case),
        SORT_LOCALE_STRING => locale(&text(one, warn), &text(two, warn)),
        _ => one.compare(two),
    }
}

/// How two keys compare under `flags`. Two ints never compare the same.
fn keys(flags: i64, one: &Key, two: &Key, warn: &mut Warn<'_>) -> Ordering {
    match (flags & !SORT_FLAG_CASE, one, two) {
        (SORT_NUMERIC | SORT_REGULAR, Key::Word(one), Key::Word(two)) => one.cmp(two),
        _ => data(flags, &key_value(one), &key_value(two), warn),
    }
}

/// PHP's `(float)` of a value, as `SORT_NUMERIC` reads it: what `strtod` reads at the start of a `string`.
fn double(value: &Mixed) -> f64 {
    match value {
        Mixed::Null => 0.0,
        Mixed::Bool(value) => f64::from(u8::from(*value)),
        Mixed::Int(value) => *value as f64,
        Mixed::Float(value) => *value,
        Mixed::String(text) => {
            number::numeric_prefix(text).and_then(|(written, _)| written.parse().ok()).unwrap_or(0.0)
        }
        Mixed::Array(array) => f64::from(u8::from(!array.is_empty())),
        Mixed::Map(table) | Mixed::Set(table) => f64::from(u8::from(!table.is_empty())),
        Mixed::Object(_) => 1.0,
        Mixed::Resource(resource) => resource.id() as f64,
    }
}

/// The text a sort reads a value as, borrowed from a `string`.
fn text<'value>(value: &'value Mixed, warn: &mut Warn<'_>) -> Cow<'value, [u8]> {
    match value {
        Mixed::String(text) => Cow::Borrowed(text),
        other => Cow::Owned(text_of(other, warn)),
    }
}

/// `zend_binary_strcmp`, and `zend_binary_strcasecmp` when `case` is ignored.
fn bytes(one: &[u8], two: &[u8], ignore_case: bool) -> Ordering {
    if ignore_case {
        one.iter().map(u8::to_ascii_lowercase).cmp(two.iter().map(u8::to_ascii_lowercase))
    } else {
        one.cmp(two)
    }
}

/// The C library's `strcoll`, which reads each text to its first NUL.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn locale(one: &[u8], two: &[u8]) -> Ordering {
    let ended = |text: &[u8]| {
        let mut ended: Vec<u8> = text.iter().copied().take_while(|&byte| byte != 0).collect();
        ended.push(0);
        ended
    };
    let (one, two) = (ended(one), ended(two));
    // SAFETY: both end in NUL.
    let order = unsafe { libc::strcoll(one.as_ptr().cast(), two.as_ptr().cast()) };

    order.cmp(&0)
}

/// As `strcoll` under `C.UTF-8`, the one locale there is in the browser.
#[cfg(target_arch = "wasm32")]
pub(crate) fn locale(one: &[u8], two: &[u8]) -> Ordering {
    let ended = |text: &[u8]| text.iter().copied().take_while(|&byte| byte != 0).collect::<Vec<u8>>();

    ended(one).cmp(&ended(two))
}

/// `strnatcmp_ex`: runs of digits compare by the numbers they are.
fn natural(one: &[u8], two: &[u8], ignore_case: bool) -> Ordering {
    if one.is_empty() || two.is_empty() {
        return one.len().cmp(&two.len());
    }
    // The C reads the NUL that ends each string.
    let at = |text: &[u8], place: usize| text.get(place).copied().unwrap_or(0);
    let digit = |text: &[u8], place: usize| at(text, place).is_ascii_digit();
    let (mut a, mut b) = (0, 0);
    while at(one, a) == b'0' && digit(one, a + 1) {
        a += 1;
    }
    while at(two, b) == b'0' && digit(two, b + 1) {
        b += 1;
    }
    loop {
        while ctype::is_space(at(one, a)) {
            a += 1;
        }
        while ctype::is_space(at(two, b)) {
            b += 1;
        }
        let (mut first, mut second) = (at(one, a), at(two, b));
        if first.is_ascii_digit() && second.is_ascii_digit() {
            // A run that starts with 0 is a fraction, read from the left, and any other by its length first.
            let fraction = first == b'0' || second == b'0';
            let mut bias = Ordering::Equal;
            let order = loop {
                match (digit(one, a), digit(two, b)) {
                    (false, false) => break bias,
                    (false, true) => break Ordering::Less,
                    (true, false) => break Ordering::Greater,
                    (true, true) => {}
                }
                let here = at(one, a).cmp(&at(two, b));
                if fraction && here != Ordering::Equal {
                    break here;
                }
                bias = bias.then(here);
                a += 1;
                b += 1;
            };
            if order != Ordering::Equal {
                return order;
            }
            match (a >= one.len(), b >= two.len()) {
                (true, true) => return Ordering::Equal,
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                (false, false) => (first, second) = (at(one, a), at(two, b)),
            }
        }
        if ignore_case {
            (first, second) = (first.to_ascii_uppercase(), second.to_ascii_uppercase());
        }
        if first != second {
            return first.cmp(&second);
        }
        a += 1;
        b += 1;
        match (a >= one.len(), b >= two.len()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
    }
}

/// Swaps the entries at `a` and `b` of `order` when they are the wrong way round.
fn two<T>(order: &mut [T], a: usize, b: usize, after: &mut impl FnMut(&T, &T) -> bool) {
    if after(&order[a], &order[b]) {
        order.swap(a, b);
    }
}

fn three<T>(order: &mut [T], [a, b, c]: [usize; 3], after: &mut impl FnMut(&T, &T) -> bool) {
    if !after(&order[a], &order[b]) {
        if after(&order[b], &order[c]) {
            order.swap(b, c);
            two(order, a, b, after);
        }
    } else if !after(&order[c], &order[b]) {
        order.swap(a, c);
    } else {
        order.swap(a, b);
        two(order, b, c, after);
    }
}

fn four<T>(order: &mut [T], [a, b, c, d]: [usize; 4], after: &mut impl FnMut(&T, &T) -> bool) {
    three(order, [a, b, c], after);
    if after(&order[c], &order[d]) {
        order.swap(c, d);
        if after(&order[b], &order[c]) {
            order.swap(b, c);
            two(order, a, b, after);
        }
    }
}

fn five<T>(order: &mut [T], [a, b, c, d, e]: [usize; 5], after: &mut impl FnMut(&T, &T) -> bool) {
    four(order, [a, b, c, d], after);
    if after(&order[d], &order[e]) {
        order.swap(d, e);
        if after(&order[c], &order[d]) {
            order.swap(c, d);
            if after(&order[b], &order[c]) {
                order.swap(b, c);
                two(order, a, b, after);
            }
        }
    }
}

/// Moves the entry at `from` down to `to`, one swap at a time.
fn insert<T>(order: &mut [T], from: usize, to: usize) {
    order[to..=from].rotate_right(1);
}

/// `zend_insert_sort`, for 16 entries or fewer.
fn insertion_sort<T>(order: &mut [T], after: &mut impl FnMut(&T, &T) -> bool) {
    match order.len() {
        0 | 1 => {}
        2 => two(order, 0, 1, after),
        3 => three(order, [0, 1, 2], after),
        4 => four(order, [0, 1, 2, 3], after),
        5 => five(order, [0, 1, 2, 3, 4], after),
        length => {
            for i in 1..6 {
                let mut j = i - 1;
                if !after(&order[j], &order[i]) {
                    continue;
                }
                while j != 0 {
                    j -= 1;
                    if !after(&order[j], &order[i]) {
                        j += 1;
                        break;
                    }
                }
                insert(order, i, j);
            }
            for i in 6..length {
                let mut j = i - 1;
                if !after(&order[j], &order[i]) {
                    continue;
                }
                loop {
                    j -= 2;
                    if !after(&order[j], &order[i]) {
                        j += 1;
                        if !after(&order[j], &order[i]) {
                            j += 1;
                        }
                        break;
                    }
                    if j == 0 {
                        break;
                    }
                    if j == 1 {
                        j -= 1;
                        if after(&order[i], &order[j]) {
                            j += 1;
                        }
                        break;
                    }
                }
                insert(order, i, j);
            }
        }
    }
}

/// `zend_sort`: a quicksort that leaves 16 entries or fewer to [`insertion_sort`].
pub(crate) fn zend_sort<T>(mut order: &mut [T], after: &mut impl FnMut(&T, &T) -> bool) {
    loop {
        let length = order.len();
        if length <= 16 {
            insertion_sort(order, after);
            return;
        }
        let (end, middle) = (length, length >> 1);
        if length >> 10 != 0 {
            let step = middle >> 1;
            five(order, [0, step, middle, middle + step, end - 1], after);
        } else {
            three(order, [0, middle, end - 1], after);
        }
        order.swap(1, middle);
        let pivot = 1;
        let (mut i, mut j) = (pivot + 1, end - 1);
        'partition: loop {
            while after(&order[pivot], &order[i]) {
                i += 1;
                if i == j {
                    break 'partition;
                }
            }
            j -= 1;
            if j == i {
                break;
            }
            while after(&order[j], &order[pivot]) {
                j -= 1;
                if j == i {
                    break 'partition;
                }
            }
            order.swap(i, j);
            i += 1;
            if i == j {
                break;
            }
        }
        order.swap(pivot, i - 1);
        // The shorter side is sorted by a call, and the longer one by the next turn.
        let (left, right) = order.split_at_mut(i);
        let left = &mut left[..i - 1];
        order = if left.len() < right.len() {
            zend_sort(left, after);
            right
        } else {
            zend_sort(right, after);
            left
        };
    }
}
