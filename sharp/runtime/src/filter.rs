//! ext/filter/logical_filters.c and sanitizing_filters.c: what each of `filter_var`'s filters answers of a text.

use std::net::IpAddr;

use crate::ctype::alnum;
use crate::email::is_email;
use crate::pcre::preg_test;
use crate::url::parse_url;

/// `filter_var` with `FILTER_VALIDATE_BOOLEAN` and `FILTER_NULL_ON_FAILURE`.
#[must_use]
#[inline]
pub fn boolean(text: &[u8]) -> Option<bool> {
    let text = trimmed(text);
    let is = |word: &[u8]| text.eq_ignore_ascii_case(word);
    match text.len() {
        0 => Some(false),
        1 if is(b"1") => Some(true),
        1 if is(b"0") => Some(false),
        2 if is(b"on") => Some(true),
        2 if is(b"no") => Some(false),
        3 if is(b"yes") => Some(true),
        3 if is(b"off") => Some(false),
        4 if is(b"true") => Some(true),
        5 if is(b"false") => Some(false),
        _ => None,
    }
}

/// `FILTER_FLAG_ALLOW_OCTAL`, an int written after a 0.
pub const ALLOW_OCTAL: i64 = 1;
/// `FILTER_FLAG_ALLOW_HEX`, an int written after `0x`.
pub const ALLOW_HEX: i64 = 2;
/// `FILTER_FLAG_ALLOW_THOUSAND`, a float with separators of its thousands.
pub const ALLOW_THOUSAND: i64 = 0x2000;
const IPV4: i64 = 0x0010_0000;
const IPV6: i64 = 0x0020_0000;
const NO_RES_RANGE: i64 = 0x0040_0000;
const NO_PRIV_RANGE: i64 = 0x0080_0000;
const GLOBAL_RANGE: i64 = 0x2000_0000;

/// The text with no space, tab or line break at either end.
#[must_use]
pub fn trimmed(text: &[u8]) -> &[u8] {
    let spaces = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\x0B' | b'\n');
    let start = text.iter().position(|byte| !spaces(byte)).unwrap_or(text.len());
    let end = text.iter().rposition(|byte| !spaces(byte)).map_or(start, |last| last + 1);

    &text[start..end]
}

/// `filter_var` with `FILTER_VALIDATE_INT`, before its range.
#[must_use]
pub fn int(text: &[u8], flags: i64) -> Option<i64> {
    let text = trimmed(text);
    if let [b'0', rest @ ..] = text {
        let unsigned = |digits: &[u8], radix| {
            let digits = std::str::from_utf8(digits).ok().filter(|digits| !digits.starts_with('+'))?;

            u64::from_str_radix(digits, radix).ok().map(u64::cast_signed)
        };
        return match rest {
            [b'x' | b'X', digits @ ..] if flags & ALLOW_HEX != 0 => unsigned(digits, 16),
            [b'o' | b'O', digits @ ..] if flags & ALLOW_OCTAL != 0 => unsigned(digits, 8),
            [] => Some(0),
            digits if flags & ALLOW_OCTAL != 0 => unsigned(digits, 8),
            _ => None,
        };
    }
    let digits = match text {
        [b'+' | b'-', digits @ ..] => digits,
        digits => digits,
    };
    match digits {
        b"0" => Some(0),
        [b'1'..=b'9', rest @ ..] if rest.iter().all(u8::is_ascii_digit) => std::str::from_utf8(text).ok()?.parse().ok(),
        _ => None,
    }
}

/// `filter_var` with `FILTER_VALIDATE_FLOAT`, before its range. `thousands` holds the bytes that may separate them.
#[must_use]
pub fn float(text: &[u8], flags: i64, decimal: u8, thousands: &[u8]) -> Option<f64> {
    let text = trimmed(text);
    let digits =
        |at: usize| text.get(at..).map_or(0, |rest| rest.iter().take_while(|byte| byte.is_ascii_digit()).count());
    let mut number = String::with_capacity(text.len());
    let mut at = 0;
    let copy = |number: &mut String, at: &mut usize, count: usize| {
        number.extend(text[*at..*at + count].iter().map(|&byte| char::from(byte)));
        *at += count;
    };
    if matches!(text.first(), Some(b'+' | b'-')) {
        copy(&mut number, &mut at, 1);
    }
    let mut first = true;
    loop {
        let count = digits(at);
        copy(&mut number, &mut at, count);
        match text.get(at) {
            None => {}
            Some(&byte) if byte == decimal || byte == b'e' || byte == b'E' => {}
            Some(byte) if flags & ALLOW_THOUSAND != 0 && thousands.contains(byte) => {
                if (first && !(1..=3).contains(&count)) || (!first && count != 3) {
                    return None;
                }
                first = false;
                at += 1;
                continue;
            }
            Some(_) => return None,
        }
        if !first && count != 3 {
            return None;
        }
        if text.get(at) == Some(&decimal) {
            number.push('.');
            at += 1;
            let count = digits(at);
            copy(&mut number, &mut at, count);
        }
        if matches!(text.get(at), Some(b'e' | b'E')) {
            copy(&mut number, &mut at, 1);
            if matches!(text.get(at), Some(b'+' | b'-')) {
                copy(&mut number, &mut at, 1);
            }
            let count = digits(at);
            copy(&mut number, &mut at, count);
        }
        break;
    }
    if at != text.len() {
        return None;
    }
    let value: f64 = number.parse().ok()?;
    let underflowed = value == 0.0 && number.len() > 1 && number.bytes().any(|byte| matches!(byte, b'1'..=b'9'));

    (value.is_finite() && !underflowed).then_some(value)
}

/// Whether `filter_var` with `FILTER_VALIDATE_IP` answers `text` under its flags.
#[must_use]
pub fn ip(text: &[u8], flags: i64) -> bool {
    // Only an address of IPv4 holds no `:`, so the one that is read first needs no search for it.
    let four = ipv4(text);
    if !four && !ipv6(text) {
        return false;
    }
    if (flags & (IPV4 | IPV6) == IPV4 && !four) || (flags & (IPV4 | IPV6) == IPV6 && four) {
        return false;
    }
    if flags & (GLOBAL_RANGE | NO_PRIV_RANGE | NO_RES_RANGE) == 0 {
        return true;
    }
    let Some(range) = std::str::from_utf8(text).ok().and_then(|text| special(text.parse().ok()?)) else {
        return true;
    };

    !(flags & GLOBAL_RANGE != 0 && range != Range::Global
        || flags & NO_PRIV_RANGE != 0 && range == Range::Private
        || flags & NO_RES_RANGE != 0 && range == Range::Reserved)
}

/// What RFC 6890 says of an address in a block it sets aside.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Range {
    Global,
    Private,
    Reserved,
    Other,
}

/// ext/filter's `ipv4_get_status_flags` and `ipv6_get_status_flags`: `None` for an address in no block set aside.
fn special(address: IpAddr) -> Option<Range> {
    Some(match address {
        IpAddr::V4(address) => match address.octets() {
            [0 | 127, ..] | [169, 254, ..] => Range::Reserved,
            [10, ..] | [192, 168, ..] => Range::Private,
            [172, 16..=31, ..] => Range::Private,
            [192, 88, 99, _] => Range::Global,
            [100, 64..=127, ..] | [192, 0, 0 | 2, _] | [198, 18 | 19, ..] | [198, 51, 100, _] | [203, 0, 113, _] => {
                Range::Other
            }
            [240..=255, ..] => Range::Reserved,
            _ => return None,
        },
        IpAddr::V6(address) => match address.segments() {
            [0, 0, 0, 0, 0, 0, 0, 0 | 1] | [0, 0, 0, 0, 0, 0xffff, ..] | [0xfe80..=0xfebf, ..] => Range::Reserved,
            [0x64, 0xff9b, ..] => Range::Global,
            [0xfc00..=0xfdff, ..] => Range::Private,
            [0x100, 0, 0, 0, ..] | [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] => Range::Other,
            _ => return None,
        },
    })
}

/// Whether `filter_var` with `FILTER_VALIDATE_MAC` answers `text`, with the separator the options ask for.
#[must_use]
pub fn mac(text: &[u8], wanted: Option<u8>) -> bool {
    let (tokens, length, separator) = match (text.len(), text.get(2)) {
        (14, _) => (3, 4, b'.'),
        (17, Some(&separator @ (b'-' | b':'))) => (6, 2, separator),
        _ => return false,
    };

    wanted.is_none_or(|wanted| wanted == separator)
        && (0..tokens).all(|token| {
            let from = token * (length + 1);
            let digits = text.get(from..from + length).is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));

            digits && (token == tokens - 1 || text.get(from + length) == Some(&separator))
        })
}

/// Whether `filter_var` with `FILTER_VALIDATE_DOMAIN` and no flag answers `name`.
#[must_use]
pub fn domain(name: &[u8]) -> bool {
    let name = name.strip_suffix(b".").unwrap_or(name);

    name.len() <= 253
        && !name.starts_with(b".")
        && !name.windows(2).any(|pair| pair == b"..")
        && name.split(|&byte| byte == b'.').all(|label| label.len() <= 63)
}

/// Each byte of `text` that `encoded` says, written as `&#` and its number.
#[must_use]
pub fn entities(text: &[u8], encoded: impl Fn(u8) -> bool) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len());
    for &byte in text {
        if encoded(byte) {
            written.extend_from_slice(format!("&#{byte};").as_bytes());
        } else {
            written.push(byte);
        }
    }

    written
}

/// `filter_var` with `FILTER_SANITIZE_ENCODED`: every byte but a letter, a digit, `-`, `.` and `_` as `%XX`.
#[must_use]
pub fn percent_encoded(text: &[u8]) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len());
    for &byte in text {
        if byte.is_ascii_alphanumeric() || b"-._".contains(&byte) {
            written.push(byte);
        } else {
            written.extend_from_slice(format!("%{byte:02X}").as_bytes());
        }
    }

    written
}

pub(crate) fn ipv4(text: &[u8]) -> bool {
    let mut rest = text;
    for octet in 0..4 {
        if octet > 0 {
            let [b'.', after @ ..] = rest else {
                return false;
            };
            rest = after;
        }
        // An octet is 0 to 255, with no 0 before it, which would write an octal number.
        rest = match rest {
            [b'2', b'5', b'0'..=b'5', after @ ..]
            | [b'2', b'0'..=b'4', b'0'..=b'9', after @ ..]
            | [b'1', b'0'..=b'9', b'0'..=b'9', after @ ..]
            | [b'1'..=b'9', b'0'..=b'9', after @ ..]
            | [b'0'..=b'9', after @ ..] => after,
            _ => return false,
        };
    }

    rest.is_empty()
}

/// _php_filter_validate_ipv6.
fn ipv6(text: &[u8]) -> bool {
    if !text.contains(&b':') {
        return false;
    }
    let mut blocks = 0;
    let mut length = text.len();
    if let Some(dot) = text.iter().position(|&byte| byte == b'.') {
        let start = text[..dot].iter().rposition(|&byte| byte == b':').map_or(0, |colon| colon + 1);
        if !ipv4(&text[start..]) || start < 2 {
            return false;
        }
        // The `:` before the IPv4 address stays only as the end of a `::`.
        length = if text[start - 2] == b':' { start } else { start - 1 };
        blocks = 2;
    }
    let text = &text[..length];
    let mut compressed = false;
    let mut at = 0;
    while at < text.len() {
        if text[at] == b':' {
            at += 1;
            if at >= text.len() {
                return false;
            }
            if text[at] == b':' {
                if compressed {
                    return false;
                }
                compressed = true;
                blocks += 1;
                at += 1;
                if at == text.len() {
                    return blocks <= 8;
                }
            } else if at == 1 {
                return false;
            }
        }
        let digits = text[at..].iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
        at += digits;
        blocks += 1;
        if !(1..=4).contains(&digits) || blocks > 8 {
            return false;
        }
    }

    (compressed && blocks <= 8) || blocks == 8
}

/// Whether `filter_var` with `FILTER_VALIDATE_DOMAIN` and `FILTER_FLAG_HOSTNAME` answers `name`.
#[must_use]
pub fn hostname(name: &[u8]) -> bool {
    // A trailing dot is not read.
    let end = if name.ends_with(b".") { name.len() - 1 } else { name.len() };
    if end > 253 {
        return false;
    }
    // Most names are letters, digits and single dots, which no locale reads another way.
    let mut length = 0;
    let is_plain = name.iter().all(|&byte| {
        let goes_on = byte.is_ascii_alphanumeric();
        let fits = if goes_on { length < 63 } else { byte == b'.' && length > 0 };
        length = if goes_on { length + 1 } else { 0 };

        fits
    });
    if is_plain && !name.is_empty() {
        return true;
    }
    let is_alnum = alnum();
    // A label starts and ends with a letter or a digit, but for a `-` before the trailing dot.
    let mut labels = name[..end].split(|&byte| byte == b'.').peekable();
    while let Some(label) = labels.next() {
        let (Some(&first), Some(&last)) = (label.first(), label.last()) else {
            return false;
        };
        let dotted = last == b'-' && end < name.len() && labels.peek().is_none();
        // A name in ASCII is read in vectors, and the locale is asked only about one that is not.
        let plain = label.iter().fold(true, |all, &byte| {
            let held = byte.is_ascii_alphanumeric() || byte == b'-';
            all & held
        });
        if label.len() > 63
            || !is_alnum(first)
            || !(is_alnum(last) || dotted)
            || !(plain || label.iter().all(|&byte| is_alnum(byte) || byte == b'-'))
        {
            return false;
        }
    }

    true
}

/// ext/filter's pattern for an address without `FILTER_FLAG_EMAIL_UNICODE`. Michael Rushton's, copyright 2009-10,
/// http://squiloople.com/, free to use and redistribute with this notice.
const EMAIL: &[u8] = br"/^(?!(?:(?:\x22?\x5C[\x00-\x7E]\x22?)|(?:\x22?[^\x5C\x22]\x22?)){255,})(?!(?:(?:\x22?\x5C[\x00-\x7E]\x22?)|(?:\x22?[^\x5C\x22]\x22?)){65,}@)(?:(?:[\x21\x23-\x27\x2A\x2B\x2D\x2F-\x39\x3D\x3F\x5E-\x7E]+)|(?:\x22(?:[\x01-\x08\x0B\x0C\x0E-\x1F\x21\x23-\x5B\x5D-\x7F]|(?:\x5C[\x00-\x7F]))*\x22))(?:\.(?:(?:[\x21\x23-\x27\x2A\x2B\x2D\x2F-\x39\x3D\x3F\x5E-\x7E]+)|(?:\x22(?:[\x01-\x08\x0B\x0C\x0E-\x1F\x21\x23-\x5B\x5D-\x7F]|(?:\x5C[\x00-\x7F]))*\x22)))*@(?:(?:(?!.*[^.]{64,})(?:(?:(?:xn--)?[a-z0-9]+(?:-+[a-z0-9]+)*\.){1,126}){1,}(?:(?:[a-z][a-z0-9]*)|(?:(?:xn--)[a-z0-9]+))(?:-+[a-z0-9]+)*)|(?:\[(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){7})|(?:(?!(?:.*[a-f0-9][:\]]){7,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?)))|(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){5}:)|(?:(?!(?:.*[a-f0-9]:){5,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3}:)?)))?(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))(?:\.(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))){3}))\]))$/iD";

/// The same pattern with `FILTER_FLAG_EMAIL_UNICODE`.
const UNICODE_EMAIL: &[u8] = br#"/^(?!(?:(?:\x22?\x5C[\x00-\x7E]\x22?)|(?:\x22?[^\x5C\x22]\x22?)){255,})(?!(?:(?:\x22?\x5C[\x00-\x7E]\x22?)|(?:\x22?[^\x5C\x22]\x22?)){65,}@)(?:(?:[\x21\x23-\x27\x2A\x2B\x2D\x2F-\x39\x3D\x3F\x5E-\x7E\pL\pN]+)|(?:\x22(?:[\x01-\x08\x0B\x0C\x0E-\x1F\x21\x23-\x5B\x5D-\x7F\pL\pN]|(?:\x5C[\x00-\x7F]))*\x22))(?:\.(?:(?:[\x21\x23-\x27\x2A\x2B\x2D\x2F-\x39\x3D\x3F\x5E-\x7E\pL\pN]+)|(?:\x22(?:[\x01-\x08\x0B\x0C\x0E-\x1F\x21\x23-\x5B\x5D-\x7F\pL\pN]|(?:\x5C[\x00-\x7F]))*\x22)))*@(?:(?:(?!.*[^.]{64,})(?:(?:(?:xn--)?[a-z0-9]+(?:-+[a-z0-9]+)*\.){1,126}){1,}(?:(?:[a-z][a-z0-9]*)|(?:(?:xn--)[a-z0-9]+))(?:-+[a-z0-9]+)*)|(?:\[(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){7})|(?:(?!(?:.*[a-f0-9][:\]]){7,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?)))|(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){5}:)|(?:(?!(?:.*[a-f0-9]:){5,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3}:)?)))?(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))(?:\.(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))){3}))\]))$/iDu"#;

/// Whether `filter_var` with `FILTER_VALIDATE_EMAIL` and `FILTER_FLAG_EMAIL_UNICODE` answers `address`.
#[must_use]
pub fn unicode_email(address: &[u8]) -> bool {
    address.len() <= 320 && preg_test(UNICODE_EMAIL, address, &mut |_| {}) == Ok(true)
}

/// Whether `filter_var` with `FILTER_VALIDATE_EMAIL` answers `address`.
#[must_use]
pub fn email(address: &[u8]) -> bool {
    if address.contains(&b'"') {
        return address.len() <= 320 && preg_test(EMAIL, address, &mut |_| {}) == Ok(true);
    }

    is_email(address)
}

/// Whether `filter_var` with `FILTER_VALIDATE_URL` answers `url`.
#[must_use]
pub fn url(url: &[u8]) -> bool {
    url_holding(url, false, false)
}

/// [`url`] that must also hold a path or a query, as `FILTER_FLAG_PATH_REQUIRED` and `FILTER_FLAG_QUERY_REQUIRED` ask.
#[must_use]
pub fn url_holding(url: &[u8], path: bool, query: bool) -> bool {
    // The filter first drops every byte a URL can't hold, and answers only a URL that lost none.
    // Folded without an early end, so it runs in SIMD.
    if url.iter().fold(false, |lost, byte| lost | !byte.is_ascii_graphic()) {
        return false;
    }
    let Some(parts) = parse_url(url) else {
        return false;
    };
    let Some(scheme) = parts.scheme.as_deref() else {
        return false;
    };
    if scheme.eq_ignore_ascii_case(b"http") || scheme.eq_ignore_ascii_case(b"https") {
        let Some(host) = parts.host.as_deref() else {
            return false;
        };
        let bracketed = host.len() >= 2 && host.starts_with(b"[") && host.ends_with(b"]");
        if !(hostname(host) || bracketed && ipv6(&host[1..host.len() - 1])) {
            return false;
        }
    }
    if (path && parts.path.is_none()) || (query && parts.query.is_none()) {
        return false;
    }
    if parts.host.is_none() && !matches!(scheme, b"mailto" | b"news" | b"file") {
        return false;
    }

    parts.user.as_deref().is_none_or(userinfo) && parts.pass.as_deref().is_none_or(userinfo)
}

fn userinfo(text: &[u8]) -> bool {
    let mut at = 0;
    while at < text.len() {
        if text[at].is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:".contains(&text[at]) {
            at += 1;
        } else if let [b'%', first, second, ..] = text[at..]
            && first.is_ascii_digit()
            && second.is_ascii_hexdigit()
        {
            at += 3;
        } else {
            return false;
        }
    }

    true
}
