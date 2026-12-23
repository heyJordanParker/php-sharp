//! ext/standard/pack.c's `pack` and `unpack`, with the codes the standard library passes: `C`, `N`, `J`, `P` and
//! `pack`'s `e`.

// Each code names its own byte order.
#![allow(clippy::big_endian_bytes, clippy::little_endian_bytes)]

use crate::Scalar;
use crate::ValueError;
use crate::Warn;

/// The first entry of a format and what follows it: a code, and its count, `None` for `*`.
#[inline]
fn entry(format: &[u8]) -> Option<(u8, Option<usize>, &[u8])> {
    let (&code, mut rest) = format.split_first()?;
    if let Some(after) = rest.strip_prefix(b"*") {
        return Some((code, None, after));
    }
    let mut count = None;
    while let Some((&digit @ b'0'..=b'9', after)) = rest.split_first() {
        count = Some(count.unwrap_or(0usize).saturating_mul(10).saturating_add(usize::from(digit - b'0')));
        rest = after;
    }

    Some((code, count.or(Some(1)), rest))
}

/// PHP's `pack` of `values` as `format` writes them.
///
/// # Errors
///
/// Returns PHP's `ValueError` for too few values, and one of its own for a code that isn't built.
pub fn pack(mut format: &[u8], values: &[Scalar<'_>], warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError> {
    let mut out = Vec::new();
    let mut values = values.iter();
    while let Some((code, count, rest)) = entry(format) {
        format = rest;
        let few = ValueError(match code {
            b'C' => "Type C: too few arguments",
            b'N' => "Type N: too few arguments",
            b'J' => "Type J: too few arguments",
            b'P' => "Type P: too few arguments",
            b'e' => "Type e: too few arguments",
            _ => return Err(ValueError("pack(): only the C, N, J, P and e codes are built")),
        });
        let count = count.unwrap_or(values.len());
        let Some((taken, after)) = values.as_slice().split_at_checked(count) else {
            return Err(few);
        };
        values = after.iter();
        match code {
            b'C' => out.extend(taken.iter().map(|&value| int(value, warn) as u8)),
            b'N' => append(&mut out, taken, |value| (int(value, warn) as u32).to_be_bytes()),
            b'J' => append(&mut out, taken, |value| int(value, warn).to_be_bytes()),
            b'P' => append(&mut out, taken, |value| int(value, warn).to_le_bytes()),
            _ => append(&mut out, taken, |value| value.to_float().to_le_bytes()),
        }
    }
    if values.len() > 0 {
        warn(&format!("pack(): {} arguments unused", values.len()));
    }

    Ok(out)
}

/// The value as an int, which most are already.
#[inline]
fn int(value: Scalar<'_>, warn: &mut Warn<'_>) -> i64 {
    match value {
        Scalar::Int(value) => value,
        other => converted(other, warn),
    }
}

#[cold]
#[inline(never)]
fn converted(value: Scalar<'_>, warn: &mut Warn<'_>) -> i64 {
    value.to_int(warn)
}

fn append<const SIZE: usize>(
    out: &mut Vec<u8>,
    values: &[Scalar<'_>],
    mut bytes: impl FnMut(Scalar<'_>) -> [u8; SIZE],
) {
    if out.is_empty() {
        *out = values.iter().flat_map(|&value| bytes(value)).collect();
    } else {
        out.extend(values.iter().flat_map(|&value| bytes(value)));
    }
}

/// PHP's `unpack` of `data` from `offset` with one code, as its array's values, whose keys count from 1, or `None`
/// where PHP returns false, which also warns.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the data, and one of its own for a format that isn't built.
pub fn unpack(format: &[u8], data: &[u8], offset: i64, warn: &mut Warn<'_>) -> Result<Option<Vec<i64>>, ValueError> {
    let Some(mut rest) = usize::try_from(offset).ok().and_then(|offset| data.get(offset..)) else {
        return Err(ValueError("unpack(): Argument #3 ($offset) must be contained in argument #2 ($data)"));
    };
    let Some((code, count, after)) = entry(format) else {
        return Ok(Some(Vec::new()));
    };
    let size = match code {
        b'C' => 1,
        b'N' => 4,
        b'J' | b'P' => 8,
        _ => return Err(ValueError("unpack(): only the C, N, J and P codes are built")),
    };
    if !after.is_empty() {
        return Err(ValueError("unpack(): only a format of one code is built"));
    }
    let held = rest.len() / size;
    let count = count.unwrap_or(held);
    if count > held {
        short_of(code, size, rest.len() % size, warn);
        return Ok(None);
    }
    rest = &rest[..count * size];

    Ok(Some(match code {
        b'C' => each(rest, |[byte]| i64::from(byte)),
        b'N' => each(rest, |bytes| i64::from(u32::from_be_bytes(bytes))),
        b'J' => each(rest, i64::from_be_bytes),
        _ => each(rest, i64::from_le_bytes),
    }))
}

#[cold]
#[inline(never)]
fn short_of(code: u8, size: usize, left: usize, warn: &mut Warn<'_>) {
    let were = if left == 1 { "was" } else { "were" };
    warn(&format!(
        "unpack(): Type {}: not enough input values, need {size} values but only {left} {were} provided",
        char::from(code),
    ));
}

/// Each value `data` holds.
#[inline]
fn each<const SIZE: usize>(data: &[u8], value: impl Fn([u8; SIZE]) -> i64) -> Vec<i64> {
    data.as_chunks::<SIZE>().0.iter().map(|&bytes| value(bytes)).collect()
}
