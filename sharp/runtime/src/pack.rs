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
        for _ in 0..count.unwrap_or(values.len()) {
            let value = *values.next().ok_or(ValueError(few.0))?;
            match code {
                b'C' => out.push(value.to_int(warn) as u8),
                b'N' => out.extend_from_slice(&(value.to_int(warn) as u32).to_be_bytes()),
                b'J' => out.extend_from_slice(&value.to_int(warn).to_be_bytes()),
                b'P' => out.extend_from_slice(&value.to_int(warn).to_le_bytes()),
                _ => out.extend_from_slice(&value.to_float().to_le_bytes()),
            }
        }
    }
    if values.len() > 0 {
        warn(&format!("pack(): {} arguments unused", values.len()));
    }

    Ok(out)
}

/// PHP's `unpack` of `data` from `offset` with one code, as its array's keys and values, or `None` where PHP returns
/// false, which also warns.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the data, and one of its own for a format that isn't built.
pub fn unpack(
    format: &[u8],
    data: &[u8],
    offset: i64,
    warn: &mut Warn<'_>,
) -> Result<Option<Vec<(usize, i64)>>, ValueError> {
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
    let mut values = Vec::new();
    while count.is_none_or(|count| values.len() < count) {
        let Some((bytes, after)) = rest.split_at_checked(size) else {
            if count.is_none() {
                break;
            }
            let were = if rest.len() == 1 { "was" } else { "were" };
            warn(&format!(
                "unpack(): Type {}: not enough input values, need {size} values but only {} {were} provided",
                char::from(code),
                rest.len()
            ));
            return Ok(None);
        };
        rest = after;
        let mut wide = [0; 8];
        wide[8 - size..].copy_from_slice(bytes);
        let value = if code == b'P' { i64::from_le_bytes(wide) } else { i64::from_be_bytes(wide) };
        values.push((values.len() + 1, value));
    }

    Ok(Some(values))
}
