//! ext/standard's CSV: `file.c`'s `php_fgetcsv` and `php_fputcsv`.

use std::borrow::Cow;

use memchr::memchr;
use memchr::memchr2;

/// PHP's `str_getcsv`: gives `field` each field of one record, `escape` being `None` for PHP's `""`. An empty record is
/// one field that is `None`, as PHP answers `[null]`.
pub fn str_getcsv(
    text: &[u8],
    delimiter: u8,
    enclosure: u8,
    escape: Option<u8>,
    field: &mut impl FnMut(Option<&[u8]>),
) {
    record(Cow::Borrowed(text), delimiter, enclosure, escape, &mut || None, field);
}

/// PHP's `fgetcsv` of the line a stream gave, as [`str_getcsv`], where `more` gives the stream's next line to a field
/// whose enclosure is still open.
pub fn record(
    mut text: Cow<'_, [u8]>,
    delimiter: u8,
    enclosure: u8,
    escape: Option<u8>,
    more: &mut dyn FnMut() -> Option<Vec<u8>>,
    field: &mut impl FnMut(Option<&[u8]>),
) {
    let mut limit = text.len() - line_end(&text);
    let mut at = 0;
    let mut first = true;
    loop {
        if at < limit {
            let skipped = text[at..].iter().take_while(|&&byte| byte != delimiter && space(byte)).count();
            if at + skipped < limit && text[at + skipped] == enclosure {
                at += skipped;
            }
        }
        if first && at == limit {
            return field(None);
        }
        first = false;
        if at < limit && text[at] == enclosure {
            enclosed(&mut text, &mut at, &mut limit, [delimiter, enclosure], escape, more, field);
        } else {
            let end = memchr(delimiter, &text[at..limit]).map_or(limit, |found| at + found);
            let bytes = &text[at..end];
            field(Some(&bytes[..bytes.len() - line_end(bytes)]));
            at = end;
        }
        if at >= limit {
            return;
        }
        // The delimiter.
        at += 1;
    }
}

/// How many bytes `php_fgetcsv` cuts as the line end of `text`. PHP reads the text's characters in its UTF-8 locale,
/// passes over each byte that is part of none, and cuts by the last two characters, whatever bytes follow them.
fn line_end(text: &[u8]) -> usize {
    let last = match text {
        [.., b'\r', b'\n'] => return 2,
        // The last byte alone decides.
        [.., last] if last.is_ascii() && *last != b'\n' => [0, *last],
        _ => last_characters(text),
    };
    match last {
        [b'\r', b'\n'] => 2,
        [_, b'\r' | b'\n'] => 1,
        _ => 0,
    }
}

/// `isspace` in PHP's `C.UTF-8` on Linux, where no byte above 127 is one. Apple's counts 0x85 and 0xA0.
fn space(byte: u8) -> bool {
    matches!(byte, b' ' | 0x09..=0x0D)
}

/// The first byte of each of the last two characters of `text`.
fn last_characters(text: &[u8]) -> [u8; 2] {
    let mut last = [0, 0];
    let mut rest = text;
    while let Some(&first) = rest.first() {
        let length = character_length(rest);
        if length.is_some() {
            last = [last[1], first];
        }
        rest = &rest[length.unwrap_or(1)..];
    }

    last
}

/// The length of the character `text` starts with, as PHP's `mblen` reads one in glibc's UTF-8 locale: a code point up
/// to `0x7FFF_FFFF` in its shortest form, and no surrogate.
fn character_length(text: &[u8]) -> Option<usize> {
    let first = *text.first()?;
    // The least second byte of a shortest form that starts with `first`.
    let (length, least) = match first {
        0x00..=0x7F => return Some(1),
        0xC2..=0xDF => (2, 0x80),
        0xE0 => (3, 0xA0),
        0xE1..=0xEF => (3, 0x80),
        0xF0 => (4, 0x90),
        0xF1..=0xF7 => (4, 0x80),
        0xF8 => (5, 0x88),
        0xF9..=0xFB => (5, 0x80),
        0xFC => (6, 0x84),
        0xFD => (6, 0x80),
        _ => return None,
    };
    let tail = text.get(1..length)?;
    let surrogate = first == 0xED && tail.first().is_some_and(|&second| second >= 0xA0);
    let continued = tail.iter().all(|&byte| byte & 0xC0 == 0x80);

    (continued && !surrogate && tail.first().is_some_and(|&second| second >= least)).then_some(length)
}

/// Gives `field` the one that opens with an enclosure at `at`, leaving `at` on the delimiter after it, or at `limit`.
fn enclosed(
    text: &mut Cow<'_, [u8]>,
    at: &mut usize,
    limit: &mut usize,
    [delimiter, enclosure]: [u8; 2],
    escape: Option<u8>,
    more: &mut dyn FnMut() -> Option<Vec<u8>>,
    field: &mut impl FnMut(Option<&[u8]>),
) {
    // What the field has before `from`, which most have nothing of.
    let mut before = Vec::new();
    let mut from = *at + 1;
    let mut here = from;
    let mut escaped = false;
    loop {
        if !escaped && here < *limit {
            let ends = memchr2(enclosure, escape.unwrap_or(enclosure), &text[here..*limit]);
            here = ends.map_or(*limit, |found| here + found);
        }
        if here >= *limit {
            before.extend_from_slice(&text[from..here]);
            // An enclosure left open holds the line's end too, and the lines after it.
            before.extend_from_slice(&text[*limit..]);
            if let Some(next) = more() {
                *text = Cow::Owned(next);
                *limit = text.len() - line_end(text);
                (from, here, escaped) = (0, 0, false);
                continue;
            }
            from = here;
            break;
        }
        let byte = text[here];
        here += 1;
        if escaped {
            escaped = false;
        } else if byte == enclosure {
            if here < *limit && text[here] == enclosure {
                before.extend_from_slice(&text[from..here]);
                here += 1;
                from = here;
            } else {
                if here >= *limit || text[here] == delimiter {
                    *at = here;
                    return match &*before {
                        [] => field(Some(&text[from..here - 1])),
                        _ => {
                            before.extend_from_slice(&text[from..here - 1]);
                            field(Some(&before));
                        }
                    };
                }
                before.extend_from_slice(&text[from..here - 1]);
                from = here;
                break;
            }
        } else if escape == Some(byte) {
            escaped = true;
        }
    }
    let end =
        if here >= *limit { here } else { memchr(delimiter, &text[here..*limit]).map_or(*limit, |found| here + found) };
    before.extend_from_slice(&text[from..end]);
    *at = end;
    field(Some(&before));
}

/// PHP's `fputcsv` line: each field, enclosed where it holds what would split it, and `end` after the last.
#[must_use]
pub fn line(fields: &[Vec<u8>], delimiter: u8, enclosure: u8, escape: Option<u8>, end: &[u8]) -> Vec<u8> {
    let mut line = Vec::new();
    for (place, field) in fields.iter().enumerate() {
        if place > 0 {
            line.push(delimiter);
        }
        let splits =
            |&byte: &u8| byte == delimiter || byte == enclosure || escape == Some(byte) || b"\n\r\t ".contains(&byte);
        if !field.iter().any(splits) {
            line.extend_from_slice(field);
            continue;
        }
        line.push(enclosure);
        let mut escaped = false;
        for &byte in field {
            if escape == Some(byte) {
                escaped = true;
            } else if !escaped && byte == enclosure {
                line.push(enclosure);
            } else {
                escaped = false;
            }
            line.push(byte);
        }
        line.push(enclosure);
    }
    line.extend_from_slice(end);

    line
}
