//! ext/standard/versioning.c.

use std::cmp::Ordering;

use crate::ValueError;
use crate::ctype;

/// PHP's `version_compare` with no operator: -1, 0 or 1.
#[must_use]
pub fn version_compare(first: &[u8], second: &[u8]) -> i64 {
    compare(until_nul(first), until_nul(second)) as i64
}

/// PHP's `version_compare` with an operator.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an operator it does not know.
pub fn version_satisfies(first: &[u8], second: &[u8], operator: &[u8]) -> Result<bool, ValueError> {
    let order = version_compare(first, second);

    Ok(match operator {
        b"<" | b"lt" => order == -1,
        b"<=" | b"le" => order != 1,
        b">" | b"gt" => order == 1,
        b">=" | b"ge" => order != -1,
        b"==" | b"=" | b"eq" => order == 0,
        b"!=" | b"<>" | b"ne" => order != 0,
        _ => return Err(ValueError("version_compare(): Argument #3 ($operator) must be a valid comparison operator")),
    })
}

/// PHP reads each version as a C string, which its first NUL ends.
fn until_nul(text: &[u8]) -> &[u8] {
    &text[..memchr::memchr(0, text).unwrap_or(text.len())]
}

/// `version` with a `.` between its parts, as php_canonicalize_version writes it.
fn canonical(version: &[u8]) -> Vec<u8> {
    let Some((&first, rest)) = version.split_first() else {
        return Vec::new();
    };
    let mut written = vec![first];
    let mut before = first;
    for &byte in rest {
        let after_dot = written.last() == Some(&b'.');
        let turns_to_digit = !before.is_ascii_digit() && before != b'.' && byte.is_ascii_digit();
        let turns_from_digit = before.is_ascii_digit() && !byte.is_ascii_digit() && byte != b'.';
        let separator = matches!(byte, b'-' | b'_' | b'+');
        if !separator && (turns_to_digit || turns_from_digit) {
            if !after_dot {
                written.push(b'.');
            }
            written.push(byte);
        } else if separator || !ctype::is_alnum(byte) {
            if !after_dot {
                written.push(b'.');
            }
        } else {
            written.push(byte);
        }
        before = byte;
    }
    if written.last() == Some(&b'.') {
        written.pop();
    }

    written
}

/// Where a part that is no number stands: `dev`, `alpha`, `beta`, `RC`, a number, then `pl`.
fn form(part: &[u8]) -> i8 {
    const FORMS: [(&[u8], i8); 10] = [
        (b"dev", 0),
        (b"alpha", 1),
        (b"a", 1),
        (b"beta", 2),
        (b"b", 2),
        (b"RC", 3),
        (b"rc", 3),
        (b"#", 4),
        (b"pl", 5),
        (b"p", 5),
    ];

    FORMS.iter().find(|(name, _)| part.starts_with(name)).map_or(-1, |&(_, order)| order)
}

/// The digits a part starts with, past its leading zeros.
fn number(part: &[u8]) -> &[u8] {
    let part = &part[part.iter().position(|&byte| byte != b'0').unwrap_or(part.len())..];

    &part[..part.iter().position(|byte| !byte.is_ascii_digit()).unwrap_or(part.len())]
}

fn starts_with_digit(text: &[u8]) -> bool {
    text.first().is_some_and(u8::is_ascii_digit)
}

fn compare(first: &[u8], second: &[u8]) -> Ordering {
    if first.is_empty() || second.is_empty() {
        return (!first.is_empty()).cmp(&!second.is_empty());
    }
    let written = |version: &[u8]| if version.starts_with(b"#") { version.to_vec() } else { canonical(version) };
    let (first, second) = (written(first), written(second));
    // What is left of each version, and whether a `.` ended its last part read.
    let (mut one, mut two) = (first.as_slice(), second.as_slice());
    let (mut more_one, mut more_two) = (true, true);
    let mut order = Ordering::Equal;
    while order == Ordering::Equal && !one.is_empty() && !two.is_empty() && more_one && more_two {
        let dot_one = memchr::memchr(b'.', one);
        let dot_two = memchr::memchr(b'.', two);
        let part_one = &one[..dot_one.unwrap_or(one.len())];
        let part_two = &two[..dot_two.unwrap_or(two.len())];
        order = match (starts_with_digit(part_one), starts_with_digit(part_two)) {
            (true, true) => {
                let (left, right) = (number(part_one), number(part_two));
                left.len().cmp(&right.len()).then_with(|| left.cmp(right))
            }
            (false, false) => form(part_one).cmp(&form(part_two)),
            (true, false) => form(b"#").cmp(&form(part_two)),
            (false, true) => form(part_one).cmp(&form(b"#")),
        };
        more_one = dot_one.is_some();
        more_two = dot_two.is_some();
        if order == Ordering::Equal {
            one = dot_one.map_or(one, |dot| &one[dot + 1..]);
            two = dot_two.map_or(two, |dot| &two[dot + 1..]);
        }
    }
    if order != Ordering::Equal {
        order
    } else if more_one {
        if starts_with_digit(one) { Ordering::Greater } else { compare(one, b"#N#") }
    } else if more_two {
        if starts_with_digit(two) { Ordering::Less } else { compare(b"#N#", two) }
    } else {
        order
    }
}
