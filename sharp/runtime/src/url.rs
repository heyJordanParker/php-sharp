//! ext/standard/url.c: `parse_url`, `rawurlencode` and `rawurldecode`.

use memchr::memchr;

use crate::ctype::is_alpha;
use crate::ctype::is_cntrl;

/// The parts of a URL, as `parse_url` answers them. Each control character of a part reads as `_`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Url {
    pub scheme: Option<Vec<u8>>,
    pub host: Option<Vec<u8>>,
    pub port: Option<u16>,
    pub user: Option<Vec<u8>>,
    pub pass: Option<Vec<u8>>,
    pub path: Option<Vec<u8>>,
    pub query: Option<Vec<u8>>,
    pub fragment: Option<Vec<u8>>,
}

/// Where the parser goes on after the scheme.
enum Next {
    /// A `:` that may start a port, at this place.
    Port(usize),
    Host(usize),
    Path(usize),
}

/// PHP's `parse_url`, or `None` for a URL it can't read.
#[must_use]
pub fn parse_url(url: &[u8]) -> Option<Url> {
    let mut parts = split(url)?;
    // Printable ASCII is no control byte, and a URL is almost all of it, which this reads many bytes at a time.
    if url.iter().fold(false, |other, &byte| other | !matches!(byte, b' '..=b'~')) {
        let Url { scheme, host, port: _, user, pass, path, query, fragment } = &mut parts;
        for part in [scheme, host, user, pass, path, query, fragment].into_iter().flatten() {
            for byte in part {
                *byte = if is_cntrl(*byte) { b'_' } else { *byte };
            }
        }
    }

    Some(parts)
}

fn split(url: &[u8]) -> Option<Url> {
    let mut parts = Url::default();
    let slashes = |at: usize| url[at..].starts_with(b"//");
    let relative = |at: usize| if slashes(at) { Next::Host(at + 2) } else { Next::Path(at) };
    let next = match url.iter().position(|&byte| byte == b':') {
        Some(colon) if colon > 0 => {
            let name = &url[..colon];
            if name.iter().all(|&byte| is_alpha(byte) || byte.is_ascii_digit() || b"+.-".contains(&byte)) {
                if colon + 1 == url.len() {
                    parts.scheme = part(name);
                    return Some(parts);
                }
                if url[colon + 1] != b'/' {
                    // `a.com:80` holds a port, and `mailto:` and `zlib:` a path.
                    let digits = url[colon + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
                    let after = url.get(colon + 1 + digits);
                    if matches!(after, None | Some(b'/')) && digits + 1 < 7 {
                        Next::Port(colon)
                    } else {
                        parts.scheme = part(name);
                        Next::Path(colon + 1)
                    }
                } else {
                    parts.scheme = part(name);
                    if url.get(colon + 2) == Some(&b'/') {
                        let file = name.eq_ignore_ascii_case(b"file") && url.get(colon + 3) == Some(&b'/');
                        if !file {
                            Next::Host(colon + 3)
                        } else if url.get(colon + 5) == Some(&b':') {
                            // `file:///c:/` keeps its drive letter at the start of the path.
                            Next::Path(colon + 4)
                        } else {
                            Next::Path(colon + 3)
                        }
                    } else {
                        Next::Path(colon + 1)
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
    let next = match next {
        Next::Port(colon) => {
            let from = colon + 1;
            let digits = url[from..].iter().take(6).take_while(|byte| byte.is_ascii_digit()).count();
            let after = url.get(from + digits);
            if (1..6).contains(&digits) && matches!(after, None | Some(b'/')) {
                parts.port = Some(read_port(&url[from..from + digits])?);
                Next::Host(if slashes(0) { 2 } else { 0 })
            } else if digits == 0 && from == url.len() {
                return None;
            } else {
                relative(0)
            }
        }
        next => next,
    };
    let path = match next {
        Next::Host(start) => {
            let end = authority(url, start, &mut parts)?;
            if end == url.len() {
                return Some(parts);
            }
            end
        }
        Next::Path(start) | Next::Port(start) => start,
    };
    rest(&url[path..], &mut parts);

    Some(parts)
}

/// Reads the login, host and port that start at `start`, and answers where they end.
fn authority(url: &[u8], mut start: usize, parts: &mut Url) -> Option<usize> {
    let end =
        url[start..].iter().position(|&byte| matches!(byte, b'/' | b'?' | b'#')).map_or(url.len(), |at| start + at);
    if let Some(at) = url[start..end].iter().rposition(|&byte| byte == b'@') {
        let login = &url[start..start + at];
        match login.iter().position(|&byte| byte == b':') {
            Some(colon) => {
                parts.user = part(&login[..colon]);
                parts.pass = part(&login[colon + 1..]);
            }
            None => parts.user = part(login),
        }
        start += at + 1;
    }
    // An IPv6 address holds colons of its own.
    let bracketed = url.get(start) == Some(&b'[') && url[end - 1] == b']';
    let colon =
        if bracketed { None } else { url[start..end].iter().rposition(|&byte| byte == b':').map(|at| start + at) };
    if let Some(colon) = colon
        && parts.port.is_none_or(|port| port == 0)
    {
        let digits = &url[colon + 1..end];
        if digits.len() > 5 {
            return None;
        }
        if !digits.is_empty() {
            parts.port = Some(read_port(digits)?);
        }
    }
    let host = &url[start..colon.unwrap_or(end)];
    if host.is_empty() {
        return None;
    }
    parts.host = part(host);

    Some(end)
}

/// Reads the path, query and fragment.
fn rest(mut text: &[u8], parts: &mut Url) {
    let whole = text.len();
    if let Some(at) = memchr(b'#', text) {
        parts.fragment = part(&text[at + 1..]);
        text = &text[..at];
    }
    if let Some(at) = memchr(b'?', text) {
        parts.query = part(&text[at + 1..]);
        text = &text[..at];
    }
    if !text.is_empty() || whole == 0 {
        parts.path = part(text);
    }
}

fn part(text: &[u8]) -> Option<Vec<u8>> {
    Some(text.to_vec())
}

/// The port C's `strtol` reads at the start of `text`, when it reads one.
fn read_port(text: &[u8]) -> Option<u16> {
    let start = text.iter().position(|byte| !matches!(byte, b' ' | b'\t'..=b'\r')).unwrap_or(text.len());
    let (negative, digits) = match &text[start..] {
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

/// The bytes RFC 3986 leaves as they are.
const UNRESERVED: [bool; 256] = {
    let mut unreserved = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        unreserved[byte] = (byte as u8).is_ascii_alphanumeric() || matches!(byte as u8, b'-' | b'.' | b'_' | b'~');
        byte += 1;
    }

    unreserved
};

/// PHP's `rawurlencode`, of RFC 3986.
#[must_use]
pub fn rawurlencode(text: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";

    let mut encoded = vec![0; text.len() * 3];
    let mut end = 0;
    for &byte in text {
        if UNRESERVED[usize::from(byte)] {
            encoded[end] = byte;
            end += 1;
        } else {
            let escaped = [b'%', DIGITS[usize::from(byte >> 4)], DIGITS[usize::from(byte & 15)]];
            encoded[end..end + 3].copy_from_slice(&escaped);
            end += 3;
        }
    }
    encoded.truncate(end);

    encoded
}

/// PHP's `rawurldecode`: a `%` that two hex digits don't follow stays.
#[must_use]
pub fn rawurldecode(text: &[u8]) -> Vec<u8> {
    // Each byte's value as a hex digit, and 16 for any other.
    const HEX: [u8; 256] = {
        let mut values = [16; 256];
        let mut value = 0;
        while value < 16 {
            values[b"0123456789abcdef"[value] as usize] = value as u8;
            values[b"0123456789ABCDEF"[value] as usize] = value as u8;
            value += 1;
        }

        values
    };
    let mut decoded: Vec<u8> = Vec::with_capacity(text.len());
    let start = decoded.as_mut_ptr();
    let mut end = start;
    let mut at = 0;
    while at < text.len() {
        let byte = if let [b'%', high, low, ..] = text[at..]
            && let (high, low) = (HEX[usize::from(high)], HEX[usize::from(low)])
            && high | low < 16
        {
            at += 3;
            (high << 4) | low
        } else {
            at += 1;
            text[at - 1]
        };
        // SAFETY: each byte written takes one of `text` or more, so `end` stays inside the capacity.
        unsafe { end.write(byte) };
        // SAFETY: as above.
        end = unsafe { end.add(1) };
    }
    // SAFETY: the loop wrote every byte up to `end`.
    let length = unsafe { end.offset_from_unsigned(start) };
    // SAFETY: as above.
    unsafe { decoded.set_len(length) };

    decoded
}
