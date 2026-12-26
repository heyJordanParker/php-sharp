//! ext/standard's CSV: `file.c`'s `php_fgetcsv` and `php_fputcsv`.

use memchr::memchr;

use crate::ctype::is_space;

/// PHP's `str_getcsv`: the fields of one record, `escape` being `None` for PHP's `""`. An empty record is one field
/// that is `None`, as PHP answers `[null]`.
#[must_use]
pub fn str_getcsv(text: &[u8], delimiter: u8, enclosure: u8, escape: Option<u8>) -> Vec<Option<Vec<u8>>> {
    record(text.to_vec(), delimiter, enclosure, escape, &mut || None)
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
            let skipped = text[at..].iter().take_while(|&&byte| byte != delimiter && is_space(byte)).count();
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

/// The bytes of the one line end `text` ends with.
fn line_end(text: &[u8]) -> usize {
    match text {
        [.., b'\r', b'\n'] => 2,
        [.., b'\r' | b'\n'] => 1,
        _ => 0,
    }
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
