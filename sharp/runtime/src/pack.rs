//! ext/standard/pack.c's `pack` and `unpack`.

// Each code names its own byte order.
#![allow(clippy::big_endian_bytes, clippy::little_endian_bytes, clippy::host_endian_bytes)]

use crate::Scalar;
use crate::Warn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::value::Key;
use crate::value::Text;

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

/// Why PHP refuses a format of `pack` or `unpack`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

/// PHP's `pack` of `values` as `format` writes them.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a code PHP has none of, or too few values.
pub fn pack(mut format: &[u8], values: &[Scalar<'_>], warn: &mut Warn<'_>) -> Result<Vec<u8>, Refused> {
    let mut out = Vec::new();
    let mut values = values.iter();
    // Where the next byte goes, which `X` and `@` move back.
    let mut at = 0;
    let mut end = 0;
    while let Some((code, count, rest)) = entry(format) {
        format = rest;
        let letter = char::from(code);
        let refused = |why: &str| Refused(format!("Type {letter}: {why}"));
        match code {
            b'x' | b'X' | b'@' => {
                let count = count.unwrap_or_else(|| {
                    warn(&format!("pack(): Type {letter}: '*' ignored"));
                    1
                });
                match code {
                    b'x' => {
                        out.truncate(at);
                        filled(&mut out, count, 0)?;
                        at += count;
                    }
                    b'X' => {
                        at = at.checked_sub(count).unwrap_or_else(|| {
                            warn(&format!("pack(): Type {letter}: outside of string"));
                            0
                        });
                    }
                    _ => {
                        out.truncate(at);
                        resized(&mut out, count)?;
                        at = count;
                    }
                }
            }
            b'a' | b'A' | b'Z' | b'h' | b'H' => {
                let value = values.next().ok_or_else(|| refused("not enough arguments"))?;
                let text = value.to_text(warn);
                out.truncate(at);
                resized(&mut out, at)?;
                if matches!(code, b'h' | b'H') {
                    let count = count.unwrap_or(text.len());
                    if count > text.len() {
                        warn(&format!("pack(): Type {letter}: not enough characters in string"));
                    }
                    nibbles(&mut out, &text[..count.min(text.len())], code == b'H', warn);
                } else {
                    let count = count.unwrap_or_else(|| text.len() + usize::from(code == b'Z'));
                    // `Z` ends what it writes in NUL.
                    let kept = count.saturating_sub(usize::from(code == b'Z')).min(text.len());
                    out.extend_from_slice(&text[..kept]);
                    filled(&mut out, count - kept, if code == b'A' { b' ' } else { 0 })?;
                }
                at = out.len();
            }
            _ => {
                let size = size(code).ok_or_else(|| refused("unknown format code"))?;
                let count = count.unwrap_or(values.len());
                let (taken, after) =
                    values.as_slice().split_at_checked(count).ok_or_else(|| refused("too few arguments"))?;
                values = after.iter();
                out.truncate(at);
                resized(&mut out, at)?;
                match code {
                    b'c' | b'C' => out.extend(taken.iter().map(|&value| int(value, warn) as u8)),
                    b's' | b'S' => append(&mut out, taken, |value| (int(value, warn) as u16).to_ne_bytes()),
                    b'n' => append(&mut out, taken, |value| (int(value, warn) as u16).to_be_bytes()),
                    b'v' => append(&mut out, taken, |value| (int(value, warn) as u16).to_le_bytes()),
                    b'i' | b'I' | b'l' | b'L' => {
                        append(&mut out, taken, |value| (int(value, warn) as u32).to_ne_bytes());
                    }
                    b'N' => append(&mut out, taken, |value| (int(value, warn) as u32).to_be_bytes()),
                    b'V' => append(&mut out, taken, |value| (int(value, warn) as u32).to_le_bytes()),
                    b'q' | b'Q' => append(&mut out, taken, |value| int(value, warn).to_ne_bytes()),
                    b'J' => append(&mut out, taken, |value| int(value, warn).to_be_bytes()),
                    b'P' => append(&mut out, taken, |value| int(value, warn).to_le_bytes()),
                    b'f' => append(&mut out, taken, |value| (value.to_float() as f32).to_ne_bytes()),
                    b'g' => append(&mut out, taken, |value| (value.to_float() as f32).to_le_bytes()),
                    b'G' => append(&mut out, taken, |value| (value.to_float() as f32).to_be_bytes()),
                    b'd' => append(&mut out, taken, |value| value.to_float().to_ne_bytes()),
                    b'e' => append(&mut out, taken, |value| value.to_float().to_le_bytes()),
                    _ => append(&mut out, taken, |value| value.to_float().to_be_bytes()),
                }
                at += count * size;
            }
        }
        end = end.max(at);
    }
    if values.len() > 0 {
        warn(&format!("pack(): {} arguments unused", values.len()));
    }
    // `X` leaves the bytes it moved back over until something writes on them, and `@` adds NULs up to its place.
    resized(&mut out, at)?;
    out.truncate(at);

    Ok(out)
}

/// The bytes one value of a code that takes a number fills.
fn size(code: u8) -> Option<usize> {
    Some(match code {
        b'c' | b'C' => 1,
        b's' | b'S' | b'n' | b'v' => 2,
        b'i' | b'I' | b'l' | b'L' | b'N' | b'V' | b'f' | b'g' | b'G' => 4,
        b'q' | b'Q' | b'J' | b'P' | b'd' | b'e' | b'E' => 8,
        _ => return None,
    })
}

/// Fills `out` with NULs up to `length`, where it is shorter.
fn resized(out: &mut Vec<u8>, length: usize) -> Result<(), Refused> {
    match length.checked_sub(out.len()) {
        Some(missing) => filled(out, missing, 0),
        None => Ok(()),
    }
}

fn filled(out: &mut Vec<u8>, count: usize, byte: u8) -> Result<(), Refused> {
    if count > i32::MAX as usize || out.try_reserve(count).is_err() {
        return Err(Refused("pack(): integer overflow in format string".to_owned()));
    }
    out.resize(out.len() + count, byte);

    Ok(())
}

/// The bytes the hex digits write, two a byte, the first of the two the high one for `H`.
fn nibbles(out: &mut Vec<u8>, digits: &[u8], high_first: bool, warn: &mut Warn<'_>) {
    for pair in digits.chunks(2) {
        let mut byte = 0;
        for (place, &digit) in pair.iter().enumerate() {
            let value = char::from(digit).to_digit(16).unwrap_or_else(|| {
                let code = if high_first { 'H' } else { 'h' };
                warn(&format!("pack(): Type {code}: illegal hex digit {}", char::from(digit)));
                0
            });
            byte |= (value as u8) << if (place == 0) == high_first { 4 } else { 0 };
        }
        out.push(byte);
    }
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

/// PHP's `unpack` of `data` from `offset`: the values under their names, or `None` where PHP returns false, which
/// also warns.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the data or a code PHP has none of.
pub fn unpack(format: &[u8], data: &[u8], offset: i64, warn: &mut Warn<'_>) -> Result<Option<Array>, Refused> {
    let Some(data) = usize::try_from(offset).ok().and_then(|offset| data.get(offset..)) else {
        let why = "unpack(): Argument #3 ($offset) must be contained in argument #2 ($data)";

        return Err(Refused(why.to_owned()));
    };
    // Made at the first value, since a format of one code returns an array of its own.
    let mut found: Option<Array> = None;
    let mut at = 0;
    for part in format.split(|&byte| byte == b'/') {
        let Some((code, count, name)) = entry(part) else {
            continue;
        };
        let letter = char::from(code);
        let name = &name[..name.len().min(200)];
        match code {
            b'x' | b'X' | b'@' => {
                let count = count.unwrap_or_else(|| {
                    if code != b'x' {
                        warn(&format!("unpack(): Type {letter}: '*' ignored"));
                        return 1;
                    }
                    data.len().saturating_sub(at)
                });
                match code {
                    b'x' => {
                        if count > data.len().saturating_sub(at) {
                            short_of(code, 1, 0, warn);
                            return Ok(None);
                        }
                        at += count;
                    }
                    b'X' => {
                        at = at.checked_sub(count).unwrap_or_else(|| {
                            warn(&format!("unpack(): Type {letter}: outside of string"));
                            0
                        });
                    }
                    _ if count <= data.len() => at = count,
                    _ => warn(&format!("unpack(): Type {letter}: outside of string")),
                }
            }
            b'a' | b'A' | b'Z' | b'h' | b'H' => {
                let rest = data.get(at..).unwrap_or_default();
                let hex = matches!(code, b'h' | b'H');
                let length = count.map_or(rest.len(), |count| if hex { count.div_ceil(2) } else { count });
                let Some(taken) = rest.get(..length) else {
                    short_of(code, length, rest.len(), warn);
                    return Ok(None);
                };
                let value = match code {
                    b'A' => {
                        let spaces = |byte: &u8| matches!(byte, b' ' | 0 | b'\t' | b'\r' | b'\n');
                        let end = taken.iter().rposition(|byte| !spaces(byte)).map_or(0, |last| last + 1);

                        taken[..end].to_vec()
                    }
                    b'Z' => taken.split(|&byte| byte == 0).next().unwrap_or_default().to_vec(),
                    b'a' => taken.to_vec(),
                    _ => hex_digits(taken, count.unwrap_or(length * 2), code == b'H'),
                };
                found.get_or_insert_with(Array::new).insert(key(name, 0, false), Mixed::String(Text::new(value)));
                at += length;
            }
            _ => {
                let Some(size) = size(code) else {
                    return Err(Refused(format!("Invalid format type {letter}")));
                };
                // The keys of a format's only code all differ, so its array is made at once and no key is looked up.
                if !format.contains(&b'/') {
                    let held = data.len() / size;
                    if count.is_some_and(|count| count > held) {
                        short_of(code, size, data.len() % size, warn);
                        return Ok(None);
                    }
                    let entry = |(place, taken)| (key(name, place, count != Some(1)), number(code, taken));
                    let taken = data.chunks_exact(size).take(count.unwrap_or(held));

                    let entries = taken.enumerate().map(entry);
                    // Values with no name count from 1, so they are no list unless there is none.
                    return Ok(Some(if name.is_empty() && count != Some(0) && held != 0 {
                        Array::keyed(entries)
                    } else {
                        Array::distinct(entries.collect())
                    }));
                }
                let mut place = 0;
                while count.is_none_or(|count| place < count) {
                    let left = data.len().saturating_sub(at);
                    let Some(taken) = data.get(at..at + size) else {
                        if count.is_none() {
                            break;
                        }
                        short_of(code, size, left, warn);
                        return Ok(None);
                    };
                    found
                        .get_or_insert_with(Array::new)
                        .insert(key(name, place, count != Some(1)), number(code, taken));
                    at += size;
                    place += 1;
                }
            }
        }
    }

    Ok(Some(found.unwrap_or_default()))
}

/// Where `unpack` puts a value: the code's name, with its number among the code's values where it has several, or no
/// name. A name that writes an int is that int, as in any PHP array.
#[inline]
fn key(name: &[u8], place: usize, several: bool) -> Key {
    let number = place.saturating_add(1);
    if name.is_empty() {
        return Key::Word(i64::try_from(number).unwrap_or(i64::MAX));
    }
    let mut key = name.to_vec();
    if several {
        key.extend_from_slice(itoa::Buffer::new().format(number).as_bytes());
    }

    key_of(&Text::new(key))
}

/// The value the bytes of a code that takes a number hold.
#[inline]
fn number(code: u8, bytes: &[u8]) -> Mixed {
    fn held<const SIZE: usize>(bytes: &[u8]) -> [u8; SIZE] {
        bytes.try_into().unwrap_or([0; SIZE])
    }
    let int = match code {
        b'c' => i64::from(i8::from_ne_bytes(held(bytes))),
        b'C' => i64::from(u8::from_ne_bytes(held(bytes))),
        b's' => i64::from(i16::from_ne_bytes(held(bytes))),
        b'S' => i64::from(u16::from_ne_bytes(held(bytes))),
        b'n' => i64::from(u16::from_be_bytes(held(bytes))),
        b'v' => i64::from(u16::from_le_bytes(held(bytes))),
        b'i' | b'l' => i64::from(i32::from_ne_bytes(held(bytes))),
        b'I' | b'L' => i64::from(u32::from_ne_bytes(held(bytes))),
        b'N' => i64::from(u32::from_be_bytes(held(bytes))),
        b'V' => i64::from(u32::from_le_bytes(held(bytes))),
        b'q' | b'Q' => i64::from_ne_bytes(held(bytes)),
        b'J' => i64::from_be_bytes(held(bytes)),
        b'P' => i64::from_le_bytes(held(bytes)),
        b'f' => return Mixed::Float(f64::from(f32::from_ne_bytes(held(bytes)))),
        b'g' => return Mixed::Float(f64::from(f32::from_le_bytes(held(bytes)))),
        b'G' => return Mixed::Float(f64::from(f32::from_be_bytes(held(bytes)))),
        b'd' => return Mixed::Float(f64::from_ne_bytes(held(bytes))),
        b'e' => return Mixed::Float(f64::from_le_bytes(held(bytes))),
        _ => return Mixed::Float(f64::from_be_bytes(held(bytes))),
    };

    Mixed::Int(int)
}

/// The first `count` hex digits the bytes write.
fn hex_digits(bytes: &[u8], count: usize, high_first: bool) -> Vec<u8> {
    let digit = |nibble: u8| b"0123456789abcdef"[usize::from(nibble)];
    let pair = |&byte: &u8| {
        let (high, low) = (digit(byte >> 4), digit(byte & 15));
        if high_first { [high, low] } else { [low, high] }
    };

    bytes.iter().flat_map(pair).take(count).collect()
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
