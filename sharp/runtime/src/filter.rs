//! ext/filter/logical_filters.c: what `filter_var` answers for each filter the standard library passes it.

use crate::ctype::alnum;
use crate::email::is_email;
use crate::pcre::preg_test;
use crate::url::parse_url;

/// `filter_var` with `FILTER_VALIDATE_BOOLEAN` and `FILTER_NULL_ON_FAILURE`.
#[must_use]
#[inline]
pub fn boolean(text: &[u8]) -> Option<bool> {
    let spaces = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\x0B' | b'\n');
    let start = text.iter().position(|byte| !spaces(byte)).unwrap_or(text.len());
    let end = text.iter().rposition(|byte| !spaces(byte)).map_or(start, |last| last + 1);
    let text = &text[start..end];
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

/// Whether `filter_var` with `FILTER_VALIDATE_IP` answers `text`.
#[must_use]
pub fn ip(text: &[u8]) -> bool {
    ipv4(text) || ipv6(text)
}

pub(crate) fn ipv4(text: &[u8]) -> bool {
    let (mut dots, mut digits, mut value) = (0, 0, 0u32);
    for &byte in text {
        match byte {
            b'0'..=b'9' => {
                // A leading 0 would write an octal number, which no address holds.
                if digits > 0 && value == 0 {
                    return false;
                }
                value = value * 10 + u32::from(byte - b'0');
                digits += 1;
                if value > 255 {
                    return false;
                }
            }
            b'.' if digits > 0 => {
                dots += 1;
                digits = 0;
                value = 0;
            }
            _ => return false,
        }
    }

    dots == 3 && digits > 0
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
