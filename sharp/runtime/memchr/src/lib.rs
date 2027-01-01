//! The functions of the crate `memchr` that `sharp-runtime` calls, each a loop over the bytes. The crate's own read
//! sixteen bytes at a time, in code that stands at each call, and a page's program is downloaded before it runs.
#![no_std]

/// Where the first byte equal to `byte` is.
#[inline(never)]
#[must_use]
pub fn memchr(byte: u8, text: &[u8]) -> Option<usize> {
    text.iter().position(|&read| read == byte)
}

/// Where the last byte equal to `byte` is.
#[inline(never)]
#[must_use]
pub fn memrchr(byte: u8, text: &[u8]) -> Option<usize> {
    text.iter().rposition(|&read| read == byte)
}

/// Where the first byte equal to either is.
#[inline(never)]
#[must_use]
pub fn memchr2(one: u8, other: u8, text: &[u8]) -> Option<usize> {
    text.iter().position(|&read| read == one || read == other)
}

/// Where the first byte equal to one of the three is.
#[inline(never)]
#[must_use]
pub fn memchr3(one: u8, two: u8, three: u8, text: &[u8]) -> Option<usize> {
    text.iter().position(|&read| read == one || read == two || read == three)
}

/// Each place of `byte`.
#[must_use]
pub fn memchr_iter(byte: u8, text: &[u8]) -> impl DoubleEndedIterator<Item = usize> + Clone {
    text.iter().enumerate().filter_map(move |(at, &read)| (read == byte).then_some(at))
}

/// Each place of `byte`, the last first.
#[must_use]
pub fn memrchr_iter(byte: u8, text: &[u8]) -> impl DoubleEndedIterator<Item = usize> + Clone {
    memchr_iter(byte, text).rev()
}

/// Each place of either byte.
#[must_use]
pub fn memchr2_iter(one: u8, other: u8, text: &[u8]) -> impl DoubleEndedIterator<Item = usize> + Clone {
    text.iter().enumerate().filter_map(move |(at, &read)| (read == one || read == other).then_some(at))
}
