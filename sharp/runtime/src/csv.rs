//! ext/standard's CSV: `file.c`'s `php_fgetcsv` and `php_fputcsv`.

use memchr::memchr;
use memchr::memchr2;

use crate::escapes::Escapes;
use crate::string::append;
use crate::value::bytes_rank;
use crate::wide_loops;

/// PHP's `str_getcsv`: the fields of one record, `escape` being `None` for PHP's `""`. An empty record is one field
/// that is `None`, as PHP answers `[null]`.
#[must_use]
pub fn str_getcsv(text: &[u8], delimiter: u8, enclosure: u8, escape: Option<u8>) -> Vec<Option<Vec<u8>>> {
    record(text.to_vec(), delimiter, enclosure, escape, &mut || None)
}

/// Whether the text is one record: each of its fields, between two commas, is quoted whole with each quote inside it
/// doubled, or has no quote.
#[must_use]
pub fn is_record(text: &[u8]) -> bool {
    let mut at = 0;
    loop {
        if text.get(at) == Some(&b'"') {
            at += 1;
            loop {
                let Some(quote) = memchr(b'"', &text[at..]) else {
                    return false;
                };
                at += quote + 1;
                if text.get(at) != Some(&b'"') {
                    break;
                }
                at += 1;
            }
        } else if let Some(end) = memchr2(b'"', b',', &text[at..]) {
            at += end;
        } else {
            return true;
        }
        match text.get(at) {
            Some(b',') => at += 1,
            left => return left.is_none(),
        }
    }
}

/// [`str_getcsv`] of a text with no enclosure in it, as parts of the text, or none where it has one. The one field of an
/// empty record is empty.
#[must_use]
pub fn plain_fields(text: &[u8], delimiter: u8, enclosure: u8) -> Option<Vec<&[u8]>> {
    if memchr(enclosure, text).is_some() {
        return None;
    }
    let record = &text[..text.len() - line_end(text)];

    let mut fields = Vec::new();
    let mut start = 0;
    let mut cut = |end: usize| {
        let field = &record[start..end];
        fields.push(&field[..field.len() - line_end(field)]);
        start = end + 1;

        true
    };
    wide_loops::each_place(record, delimiter, &mut cut);
    cut(record.len());

    Some(fields)
}

/// The fields as one record with no line end: one that holds a comma, a quote or the end of a line is quoted.
#[must_use]
pub fn row<'field>(fields: impl Iterator<Item = &'field [u8]> + Clone) -> Vec<u8> {
    let length = fields.clone().map(|field| field.len() + 1).sum();
    let mut record = Vec::with_capacity(length);
    for (place, field) in fields.enumerate() {
        if place > 0 {
            record.push(b',');
        }
        if !is_split(field) {
            append(&mut record, field);
            continue;
        }
        record.push(b'"');
        for (place, part) in field.split(|&byte| byte == b'"').enumerate() {
            if place > 0 {
                record.extend_from_slice(b"\"\"");
            }
            record.extend_from_slice(part);
        }
        record.push(b'"');
    }

    record
}

/// A record holds a field as it is that has none of these.
static WHOLE: Escapes = Escapes::PLAIN.left(b',').left(b'"').left(b'\r').left(b'\n');

/// Whether the field holds a comma, a quote or the end of a line.
#[inline]
fn is_split(field: &[u8]) -> bool {
    let splits = |bytes: [u8; 8]| {
        // The high bit of a byte that is 0 is set, and of one after it perhaps, which then changes nothing.
        let zero = |word: u64| word.wrapping_sub(u64::MAX / 0xFF) & !word;
        let word = bytes_rank(bytes);

        b",\"\r\n".iter().fold(0, |found, &byte| found | zero(word ^ (u64::MAX / 0xFF * u64::from(byte))))
            & (u64::MAX / 0xFF * 0x80)
    };
    match (field.first_chunk::<8>(), field.last_chunk::<8>()) {
        (Some(first), Some(last)) if field.len() <= 16 => splits(*first) | splits(*last) != 0,
        (Some(_), _) => WHOLE.run(field) < field.len(),
        _ => match (field.first_chunk::<4>(), field.last_chunk::<4>()) {
            (Some(&[a, b, c, d]), Some(&[e, f, g, h])) => splits([a, b, c, d, e, f, g, h]) != 0,
            _ => field.iter().any(|byte| matches!(byte, b',' | b'"' | b'\r' | b'\n')),
        },
    }
}

/// PHP's `fgetcsv` of the line a stream gave, as [`str_getcsv`], where `more` gives the stream's next line to a field
/// whose enclosure is still open.
pub fn record(
    mut text: Vec<u8>,
    delimiter: u8,
    enclosure: u8,
    escape: Option<u8>,
    more: &mut dyn FnMut() -> Option<Vec<u8>>,
) -> Vec<Option<Vec<u8>>> {
    let mut limit = text.len() - line_end(&text);
    let mut fields = Vec::new();
    let mut at = 0;
    loop {
        if at < limit {
            let skipped = text[at..].iter().take_while(|&&byte| byte != delimiter && space(byte)).count();
            if at + skipped < limit && text[at + skipped] == enclosure {
                at += skipped;
            }
        }
        if fields.is_empty() && at == limit {
            return vec![None];
        }
        let field = if at < limit && text[at] == enclosure {
            enclosed(&mut text, &mut at, &mut limit, [delimiter, enclosure], escape, more)
        } else {
            let end = memchr(delimiter, &text[at..limit]).map_or(limit, |found| at + found);
            let field = &text[at..end];
            at = end;
            field[..field.len() - line_end(field)].to_vec()
        };
        fields.push(Some(field));
        if at >= limit {
            return fields;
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

/// The field that opens with an enclosure at `at`, leaving `at` on the delimiter after it, or at `limit`.
fn enclosed(
    text: &mut Vec<u8>,
    at: &mut usize,
    limit: &mut usize,
    [delimiter, enclosure]: [u8; 2],
    escape: Option<u8>,
    more: &mut dyn FnMut() -> Option<Vec<u8>>,
) -> Vec<u8> {
    let mut field = Vec::new();
    let mut from = *at + 1;
    let mut here = from;
    let mut escaped = false;
    loop {
        if here >= *limit {
            field.extend_from_slice(&text[from..here]);
            // An enclosure left open holds the line's end too, and the lines after it.
            field.extend_from_slice(&text[*limit..]);
            if let Some(next) = more() {
                *text = next;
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
                field.extend_from_slice(&text[from..here]);
                here += 1;
                from = here;
            } else {
                field.extend_from_slice(&text[from..here - 1]);
                from = here;
                break;
            }
        } else if escape == Some(byte) {
            escaped = true;
        }
    }
    let end =
        if here >= *limit { here } else { memchr(delimiter, &text[here..*limit]).map_or(*limit, |found| here + found) };
    field.extend_from_slice(&text[from..end]);
    *at = end;

    field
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

#[cfg(test)]
mod tests {
    use super::is_record;
    use super::is_split;
    use super::plain_fields;

    #[test]
    fn a_record_quotes_a_field_whole_or_not_at_all() {
        for record in ["", "a", "a,b", ",", "\"\"", "\"a,b\"", "a,\"b \"\"c\"\" d\",e", "\"a\",", "a\nb,c", "\"\"\"\""]
        {
            assert!(is_record(record.as_bytes()), "{record}");
        }
        for broken in ["\"", "a\"b", "\"a", "\"a\"b", "a,\"b\"c", "\"\"\"", "a,\"", "a\"", "\"a\" ,b"] {
            assert!(!is_record(broken.as_bytes()), "{broken}");
        }
    }

    #[test]
    fn a_field_that_splits_is_told_by_a_byte_at_any_place() {
        for length in 0..40 {
            let field = vec![b'a'; length];
            assert!(!is_split(&field));
            for at in 0..length {
                for byte in 0..=255 {
                    let mut field = field.clone();
                    field[at] = byte;
                    assert_eq!(is_split(&field), b",\"\r\n".contains(&byte), "{byte} at {at} of {length}");
                }
            }
        }
    }

    #[test]
    fn the_fields_of_a_plain_record_stand_between_its_commas() {
        let fields = |text: &'static str| plain_fields(text.as_bytes(), b',', b'"');
        assert_eq!(fields("a,,bc,"), Some(vec![&b"a"[..], b"", b"bc", b""]));
        assert_eq!(fields(""), Some(vec![&b""[..]]));
        assert_eq!(fields("a\n,b\r\n"), Some(vec![&b"a"[..], b"b"]));
        assert_eq!(fields("a,\"b\""), None);
    }
}
