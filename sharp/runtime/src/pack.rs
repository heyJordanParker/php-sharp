//! ext/standard/pack.c's `pack` and `unpack`, with the codes the standard library passes: `C`, `N`, `J`, `P` and
//! `pack`'s `e`.

// Each code names its own byte order.
#![allow(clippy::big_endian_bytes, clippy::little_endian_bytes)]

use crate::Scalar;
use crate::ValueError;
use crate::Warn;

/// The entries of a format: a code, and its count, `None` for `*`.
fn entries(mut format: &[u8]) -> impl Iterator<Item = (u8, Option<usize>)> + '_ {
    std::iter::from_fn(move || {
        let (&code, mut rest) = format.split_first()?;
        let mut count = Some(1);
        if let Some(after) = rest.strip_prefix(b"*") {
            count = None;
            rest = after;
        } else {
            let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            if digits > 0 {
                let value = rest[..digits]
                    .iter()
                    .fold(0usize, |value, digit| value.saturating_mul(10).saturating_add(usize::from(digit - b'0')));
                count = Some(value);
                rest = &rest[digits..];
            }
        }
        format = rest;

        Some((code, count))
    })
}

/// PHP's `pack` of `values` as `format` writes them.
///
/// # Errors
///
/// Returns PHP's `ValueError` for too few values, and one of its own for a code that isn't built.
pub fn pack(format: &[u8], values: &[Scalar<'_>], warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError> {
    let mut out = Vec::new();
    let mut values = values.iter();
    for (code, count) in entries(format) {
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
        // Most values are ints already, which the loop reads with no call.
        let mut int = |value: Scalar<'_>| match value {
            Scalar::Int(value) => value,
            other => other.to_int(warn),
        };
        match code {
            b'C' => out.extend(taken.iter().map(|&value| int(value) as u8)),
            b'N' => append(&mut out, taken, |value| (int(value) as u32).to_be_bytes()),
            b'J' => append(&mut out, taken, |value| int(value).to_be_bytes()),
            b'P' => append(&mut out, taken, |value| int(value).to_le_bytes()),
            _ => append(&mut out, taken, |value| value.to_float().to_le_bytes()),
        }
    }
    if values.len() > 0 {
        warn(&format!("pack(): {} arguments unused", values.len()));
    }

    Ok(out)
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
    let mut entries = entries(format);
    let Some((code, count)) = entries.next() else {
        return Ok(Some(Vec::new()));
    };
    let size = match code {
        b'C' => 1,
        b'N' => 4,
        b'J' | b'P' => 8,
        _ => return Err(ValueError("unpack(): only the C, N, J and P codes are built")),
    };
    if entries.next().is_some() {
        return Err(ValueError("unpack(): only a format of one code is built"));
    }
    let held = rest.len() / size;
    let count = count.unwrap_or(held);
    if count > held {
        let left = rest.len() % size;
        let were = if left == 1 { "was" } else { "were" };
        warn(&format!(
            "unpack(): Type {}: not enough input values, need {size} values but only {left} {were} provided",
            char::from(code),
        ));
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

/// Each value `data` holds.
fn each<const SIZE: usize>(data: &[u8], value: impl Fn([u8; SIZE]) -> i64) -> Vec<i64> {
    data.as_chunks::<SIZE>().0.iter().map(|&bytes| value(bytes)).collect()
}
