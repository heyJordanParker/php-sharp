//! ext/filter/logical_filters.c: what `filter_var` answers for each filter the standard library passes it.

use crate::pcre::preg_match;

/// `filter_var` with `FILTER_VALIDATE_BOOLEAN` and `FILTER_NULL_ON_FAILURE`.
#[must_use]
pub fn boolean(text: &[u8]) -> Option<bool> {
    let spaces = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\x0B' | b'\n');
    let start = text.iter().position(|byte| !spaces(byte)).unwrap_or(text.len());
    let end = text.iter().rposition(|byte| !spaces(byte)).map_or(start, |last| last + 1);
    let text = text[start..end].to_ascii_lowercase();

    match text.as_slice() {
        b"1" | b"true" | b"on" | b"yes" => Some(true),
        b"" | b"0" | b"false" | b"off" | b"no" => Some(false),
        _ => None,
    }
}

/// Whether `filter_var` with `FILTER_VALIDATE_IP` answers `text`.
#[must_use]
pub fn ip(text: &[u8]) -> bool {
    if text.contains(&b':') { ipv6(text) } else { ipv4(text) }
}

fn ipv4(text: &[u8]) -> bool {
    let mut numbers = 0;
    let mut valid = |number: &[u8]| {
        numbers += 1;
        // A leading 0 would write an octal number, which no address holds.
        matches!(number.len(), 1..=3)
            && number.iter().all(u8::is_ascii_digit)
            && (number.len() == 1 || number[0] != b'0')
            && number.iter().fold(0u32, |value, digit| value * 10 + u32::from(digit - b'0')) <= 255
    };

    text.split(|&byte| byte == b'.').all(&mut valid) && numbers == 4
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
    let byte = |at: usize| name.get(at).copied().unwrap_or(0);
    // A trailing dot is not read.
    let end = if name.ends_with(b".") { name.len() - 1 } else { name.len() };
    if end > 253 || !byte(0).is_ascii_alphanumeric() {
        return false;
    }
    let mut label = 1u8;
    for at in 0..end {
        if byte(at) == b'.' {
            // A label starts and ends with a letter or a digit.
            if byte(at + 1) == b'.' || !byte(at - 1).is_ascii_alphanumeric() || !byte(at + 1).is_ascii_alphanumeric() {
                return false;
            }
            label = 1;
        } else {
            if label > 63 || ((byte(at) != b'-' || byte(at + 1) == 0) && !byte(at).is_ascii_alphanumeric()) {
                return false;
            }
            label += 1;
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
    address.len() <= 320 && matches!(preg_match(EMAIL, address, &mut |_| {}), Ok(Some(_)))
}

/// Whether `filter_var` with `FILTER_VALIDATE_URL` answers `url`.
#[must_use]
pub fn url(url: &[u8]) -> bool {
    // The filter first drops every byte a URL can't hold, and answers only a URL that lost none.
    if !url.iter().all(u8::is_ascii_graphic) {
        return false;
    }
    let Some(parts) = parse_url(url) else {
        return false;
    };
    let Some(scheme) = parts.scheme else {
        return false;
    };
    if scheme.eq_ignore_ascii_case(b"http") || scheme.eq_ignore_ascii_case(b"https") {
        let Some(host) = parts.host else {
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

    parts.user.is_none_or(userinfo) && parts.password.is_none_or(userinfo)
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

/// The parts of a URL the filter reads.
#[derive(Default)]
struct Url<'url> {
    scheme: Option<&'url [u8]>,
    user: Option<&'url [u8]>,
    password: Option<&'url [u8]>,
    host: Option<&'url [u8]>,
}

/// Where ext/standard/url.c's parser goes on after the scheme.
enum Next {
    /// A `:` that may start a port, at this place.
    Port(usize),
    Host(usize),
    Path,
}

/// ext/standard/url.c's php_url_parse_ex2, or `None` for a URL it can't read.
fn parse_url(url: &[u8]) -> Option<Url<'_>> {
    let mut parts = Url::default();
    let slashes = |at: usize| url[at..].starts_with(b"//");
    let relative = |at: usize| if slashes(at) { Next::Host(at + 2) } else { Next::Path };
    let next = match url.iter().position(|&byte| byte == b':') {
        Some(colon) if colon > 0 => {
            let name = &url[..colon];
            if name.iter().all(|&byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte)) {
                if colon + 1 == url.len() {
                    parts.scheme = Some(name);
                    return Some(parts);
                }
                if url[colon + 1] != b'/' {
                    // `a.com:80` holds a port, and `mailto:` and `zlib:` a path.
                    let digits = url[colon + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
                    let after = url.get(colon + 1 + digits);
                    if matches!(after, None | Some(b'/')) && digits + 1 < 7 {
                        Next::Port(colon)
                    } else {
                        parts.scheme = Some(name);
                        Next::Path
                    }
                } else {
                    parts.scheme = Some(name);
                    if url.get(colon + 2) == Some(&b'/') {
                        let path = name.eq_ignore_ascii_case(b"file") && url.get(colon + 3) == Some(&b'/');
                        if path { Next::Path } else { Next::Host(colon + 3) }
                    } else {
                        Next::Path
                    }
                }
            } else {
                let delimiter = url.iter().position(|&byte| matches!(byte, b'?' | b'#')).unwrap_or(url.len());
                if colon + 1 < url.len() && colon < delimiter { Next::Port(colon) } else { relative(0) }
            }
        }
        Some(colon) => Next::Port(colon),
        None => relative(0),
    };
    let mut port = 0;
    let start = match next {
        Next::Port(colon) => {
            let from = colon + 1;
            let digits = url[from..].iter().take(6).take_while(|byte| byte.is_ascii_digit()).count();
            let after = url.get(from + digits);
            if (1..6).contains(&digits) && matches!(after, None | Some(b'/')) {
                port = read_port(&url[from..from + digits])?;
                Some(if slashes(0) { 2 } else { 0 })
            } else if digits == 0 && from == url.len() {
                return None;
            } else if slashes(0) {
                Some(2)
            } else {
                None
            }
        }
        Next::Host(start) => Some(start),
        Next::Path => None,
    };
    let Some(mut start) = start else {
        return Some(parts);
    };

    let end =
        url[start..].iter().position(|&byte| matches!(byte, b'/' | b'?' | b'#')).map_or(url.len(), |at| start + at);
    if let Some(at) = url[start..end].iter().rposition(|&byte| byte == b'@') {
        let login = &url[start..start + at];
        match login.iter().position(|&byte| byte == b':') {
            Some(colon) => {
                parts.user = Some(&login[..colon]);
                parts.password = Some(&login[colon + 1..]);
            }
            None => parts.user = Some(login),
        }
        start += at + 1;
    }
    let bracketed = url.get(start) == Some(&b'[') && url[end - 1] == b']';
    let colon =
        if bracketed { None } else { url[start..end].iter().rposition(|&byte| byte == b':').map(|at| start + at) };
    if let Some(colon) = colon
        && port == 0
    {
        let digits = &url[colon + 1..end];
        if digits.len() > 5 {
            return None;
        }
        if !digits.is_empty() {
            read_port(digits)?;
        }
    }
    let host = &url[start..colon.unwrap_or(end)];
    if host.is_empty() {
        return None;
    }
    parts.host = Some(host);

    Some(parts)
}

/// The port `strtol` reads at the start of `text`, when it reads one.
fn read_port(text: &[u8]) -> Option<u16> {
    let (negative, digits) = match text {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        rest => (false, rest),
    };
    let count = digits.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if count == 0 {
        return None;
    }
    let value = digits[..count].iter().fold(0u32, |value, digit| value * 10 + u32::from(digit - b'0'));

    if negative && value != 0 { None } else { u16::try_from(value).ok() }
}
