//! ext/standard's `str_getcsv`, `file.c`'s `php_fgetcsv` of one string.

use memchr::memchr;

use crate::ctype::is_space;

/// PHP's `str_getcsv`: the fields of one record, `escape` being `None` for PHP's `""`. An empty record is one field
/// that is `None`, as PHP answers `[null]`.
#[must_use]
pub fn str_getcsv(text: &[u8], delimiter: u8, enclosure: u8, escape: Option<u8>) -> Vec<Option<Vec<u8>>> {
    let limit = text.len() - line_end(text);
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
            enclosed(text, &mut at, limit, delimiter, enclosure, escape)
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
fn enclosed(text: &[u8], at: &mut usize, limit: usize, delimiter: u8, enclosure: u8, escape: Option<u8>) -> Vec<u8> {
    let mut field = Vec::new();
    let mut from = *at + 1;
    let mut here = from;
    let mut escaped = false;
    loop {
        if here >= limit {
            field.extend_from_slice(&text[from..here]);
            // An enclosure left open holds the record's line end too.
            field.extend_from_slice(&text[limit..]);
            from = here;
            break;
        }
        let byte = text[here];
        here += 1;
        if escaped {
            escaped = false;
        } else if byte == enclosure {
            if here < limit && text[here] == enclosure {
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
    let end = memchr(delimiter, &text[here..limit]).map_or(limit, |found| here + found);
    field.extend_from_slice(&text[from..end]);
    *at = end;

    field
}
