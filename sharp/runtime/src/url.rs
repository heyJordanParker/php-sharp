//! ext/standard/url.c's `parse_url` and encoders, http.c's `http_build_query`, and `parse_str`.

use std::borrow::Cow;
use std::cell::RefCell;

use memchr::memchr;

use crate::Warn;
use crate::ctype::is_alpha;
use crate::ctype::is_cntrl;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::value::Key;
use crate::value::Text;
use crate::value::no_object_key;

/// The parts of a URL, as `parse_url` answers them. Each control character of a part reads as `_`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Url<'url> {
    pub scheme: Option<Cow<'url, [u8]>>,
    pub host: Option<Cow<'url, [u8]>>,
    pub port: Option<u16>,
    pub user: Option<Cow<'url, [u8]>>,
    pub pass: Option<Cow<'url, [u8]>>,
    pub path: Option<Cow<'url, [u8]>>,
    pub query: Option<Cow<'url, [u8]>>,
    pub fragment: Option<Cow<'url, [u8]>>,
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
pub fn parse_url(url: &[u8]) -> Option<Url<'_>> {
    let mut parts = split(url)?;
    // Printable ASCII is no control byte, and a URL is almost all of it, which this reads many bytes at a time.
    if url.iter().fold(false, |other, &byte| other | !matches!(byte, b' '..=b'~')) {
        let Url { scheme, host, port: _, user, pass, path, query, fragment } = &mut parts;
        for part in [scheme, host, user, pass, path, query, fragment].into_iter().flatten() {
            for byte in part.to_mut() {
                *byte = if is_cntrl(*byte) { b'_' } else { *byte };
            }
        }
    }

    Some(parts)
}

fn split(url: &[u8]) -> Option<Url<'_>> {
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
fn authority<'url>(url: &'url [u8], mut start: usize, parts: &mut Url<'url>) -> Option<usize> {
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
fn rest<'url>(mut text: &'url [u8], parts: &mut Url<'url>) {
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

#[expect(clippy::unnecessary_wraps, reason = "each part is one a URL may lack")]
fn part(text: &[u8]) -> Option<Cow<'_, [u8]>> {
    Some(Cow::Borrowed(text))
}

/// Where the parts of a web address stand, such as `https://example.com:8080/a?b=1#c`.
///
/// None for one that holds a login, an address in brackets or a byte outside ASCII, or that no filter answers. From the
/// lowest bit, 5 bits hold the end of the scheme, 12 that of the host, 17 the port and one more, 3 how many bytes the
/// port takes with its colon, 12 the end of the path and 12 that of the query.
#[must_use]
pub fn places(url: &[u8]) -> Option<i64> {
    if url.len() >= 1 << 12 {
        return None;
    }
    let (authority, origin) = known_origin(url).or_else(|| {
        let found = origin(url)?;
        ORIGIN.with_borrow_mut(|(known, places)| {
            known.clear();
            known.extend_from_slice(&url[..found.0]);
            *places = found.1;
        });

        Some(found)
    })?;
    let path = find(url, authority, QUERY | FRAGMENT)?;
    let query = find(url, path, FRAGMENT)?;
    find(url, query, 0)?;

    Some(origin | ((path as i64) << 37) | ((query as i64) << 49))
}

thread_local! {
    /// The start of the last URL up to its path, with what [`origin`] gave of it. Those a server reads start alike.
    static ORIGIN: RefCell<(Vec<u8>, i64)> = const { RefCell::new((Vec::new(), 0)) };
}

/// What [`origin`] gives of a URL that starts as the last one.
fn known_origin(url: &[u8]) -> Option<(usize, i64)> {
    ORIGIN.with_borrow(|(known, places)| {
        let goes_on = url.strip_prefix(known.as_slice()).filter(|_| !known.is_empty())?;
        let is_whole = goes_on.first().is_none_or(|byte| PARTS[*byte as usize] & (PATH | QUERY | FRAGMENT) != 0);

        is_whole.then_some((known.len(), *places))
    })
}

/// Where the URL's path starts, and what [`places`] says of all before it.
fn origin(url: &[u8]) -> Option<(usize, i64)> {
    let scheme = if url.starts_with(b"https://") { 5 } else { 4 };
    if scheme == 4 && !url.starts_with(b"http://") {
        return None;
    }
    let start = scheme + 3;
    let host = find(url, start, PORT | PATH | QUERY | FRAGMENT)?;
    let mut authority = host;
    let mut port = 0;
    if url.get(host) == Some(&b':') {
        authority = find(url, host, PATH | QUERY | FRAGMENT)?;
        let digits = &url[host + 1..authority];
        if !(1..6).contains(&digits.len()) || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let number = digits.iter().fold(0u32, |number, digit| number * 10 + u32::from(digit - b'0'));
        port = 1 + i64::from(u16::try_from(number).ok()?);
    }
    if !crate::filter::hostname(&url[start..host]) {
        return None;
    }

    Some((authority, scheme as i64 | ((host as i64) << 5) | (port << 17) | (((authority - host) as i64) << 34)))
}

/// What a byte starts in a URL.
const PORT: u8 = 1;
const PATH: u8 = 1 << 1;
const QUERY: u8 = 1 << 2;
const FRAGMENT: u8 = 1 << 3;
/// A byte no URL holds.
const NEVER: u8 = 1 << 4;

static PARTS: [u8; 256] = {
    let mut parts = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        parts[byte] = match byte as u8 {
            b':' => PORT,
            b'/' => PATH,
            b'?' => QUERY,
            b'#' => FRAGMENT,
            byte if byte.is_ascii_graphic() => 0,
            _ => NEVER,
        };
        byte += 1;
    }

    parts
};

/// Where the part that starts at `from` ends: at a byte that starts one of `ends`, or with the URL. None where it
/// holds a byte no URL does.
fn find(url: &[u8], from: usize, ends: u8) -> Option<usize> {
    let part = |&byte: &u8| PARTS[byte as usize];
    let Some(at) = url[from..].iter().position(|byte| part(byte) & (ends | NEVER) != 0) else { return Some(url.len()) };

    (part(&url[from + at]) & ends != 0).then_some(from + at)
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

/// PHP's `urlencode`: [`rawurlencode`] of a form, where a space is `+` and `~` is escaped.
#[must_use]
pub fn urlencode(text: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::with_capacity(text.len() * 3);
    push_form(&mut encoded, text);

    encoded
}

const FORM: [u8; 256] = {
    let mut form = [0; 256];
    let mut at = 0;
    while at < 256 {
        if UNRESERVED[at] && at != b'~' as usize {
            form[at] = at as u8;
        }
        at += 1;
    }
    form[b' ' as usize] = b'+';
    form
};

fn push_form(encoded: &mut Vec<u8>, text: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";

    encoded.reserve(text.len() * 3);
    let spare = encoded.spare_capacity_mut();
    let mut end = 0;
    let mut put = |byte: u8| {
        // SAFETY: there is room for three bytes for each of the text's, and each writes at most three.
        unsafe { spare.get_unchecked_mut(end) }.write(byte);
        end += 1;
    };
    for &byte in text {
        let form = FORM[usize::from(byte)];
        if form != 0 {
            put(form);
        } else {
            put(b'%');
            put(DIGITS[usize::from(byte >> 4)]);
            put(DIGITS[usize::from(byte & 15)]);
        }
    }
    let length = encoded.len() + end;
    // SAFETY: the loop wrote the `end` bytes past the text there was.
    unsafe { encoded.set_len(length) };
}

/// PHP's `urldecode`: [`rawurldecode`], where `+` is a space.
#[must_use]
pub fn urldecode(text: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let digit = |ahead: usize| text.get(at + ahead).and_then(|&byte| char::from(byte).to_digit(16));
        let byte = text[at];
        if byte == b'%'
            && let (Some(high), Some(low)) = (digit(1), digit(2))
        {
            decoded.push((high * 16 + low) as u8);
            at += 3;
        } else {
            decoded.push(if byte == b'+' { b' ' } else { byte });
            at += 1;
        }
    }

    decoded
}

/// `PHP_QUERY_RFC1738`, which writes a space as `+`.
pub const PHP_QUERY_RFC1738: i64 = 1;
/// `PHP_QUERY_RFC3986`, which writes a space as `%20`.
pub const PHP_QUERY_RFC3986: i64 = 2;

/// PHP's `http_build_query` of an array.
///
/// # Panics
///
/// Panics for an object, whose properties its class names.
#[must_use]
pub fn http_build_query(
    data: &Array,
    numeric_prefix: &[u8],
    separator: Option<&[u8]>,
    encoding: i64,
    warn: &mut Warn<'_>,
) -> Vec<u8> {
    let mut query =
        Query { text: Vec::with_capacity(data.len() * 32), separator: separator.unwrap_or(b"&"), encoding, warn };
    query.fields(data, numeric_prefix, None);

    query.text
}

struct Query<'query, 'sink> {
    text: Vec<u8>,
    separator: &'query [u8],
    encoding: i64,
    warn: &'query mut Warn<'sink>,
}

impl Query<'_, '_> {
    fn encode(&mut self, text: &[u8]) {
        if self.encoding == PHP_QUERY_RFC3986 {
            self.text.extend_from_slice(&rawurlencode(text));
        } else {
            push_form(&mut self.text, text);
        }
    }

    /// Writes each entry, its name inside `prefix`, which ends in an encoded `[`.
    fn fields(&mut self, data: &Array, numeric_prefix: &[u8], prefix: Option<&[u8]>) {
        for (key, value) in data.iter() {
            let value = value.received();
            match value {
                Mixed::Null | Mixed::Resource(_) => continue,
                Mixed::Object(_) => panic!("http_build_query() of an object needs its class"),
                _ => {}
            }
            let start = self.text.len();
            if !matches!(value, Mixed::Array(_)) && start > 0 {
                self.text.extend_from_slice(self.separator);
            }
            let name = self.text.len();
            self.text.extend_from_slice(prefix.unwrap_or_default());
            match key {
                Key::Text(text) => self.encode(&text),
                Key::Word(word) => {
                    self.text.extend_from_slice(numeric_prefix);
                    self.text.extend_from_slice(itoa::Buffer::new().format(word).as_bytes());
                }
                Key::Object(_) => no_object_key(),
            }
            if let Mixed::Array(deeper) = &value {
                if prefix.is_some() {
                    self.text.extend_from_slice(b"%5D");
                }
                self.text.extend_from_slice(b"%5B");
                let inner = self.text.split_off(name);
                self.fields(deeper, b"", Some(&inner));
                continue;
            }
            if prefix.is_some() {
                self.text.extend_from_slice(b"%5D");
            }
            self.text.push(b'=');
            match value {
                Mixed::Bool(value) => self.text.push(if value { b'1' } else { b'0' }),
                Mixed::String(text) => self.encode(&text),
                other => {
                    let text = text_of(&other, self.warn);
                    self.encode(&text);
                }
            }
        }
    }
}

/// The most variables `parse_str` reads, PHP's `max_input_vars`.
pub(crate) const MOST_VARIABLES: usize = 1000;
/// The deepest a variable's name may nest, PHP's `max_input_nesting_level`.
const DEEPEST: usize = 64;

/// PHP's `parse_str`.
#[must_use]
pub fn parse_str(text: &[u8], warn: &mut Warn<'_>) -> Array {
    // C reads the text, which ends at its first NUL.
    post_variables(&text[..memchr(0, text).unwrap_or(text.len())], warn)
}

/// The variables of an `application/x-www-form-urlencoded` body, as PHP reads `$_POST`.
pub(crate) fn post_variables(text: &[u8], warn: &mut Warn<'_>) -> Array {
    let mut variables = Array::new();
    for (count, pair) in text.split(|&byte| byte == b'&').filter(|pair| !pair.is_empty()).enumerate() {
        if count == MOST_VARIABLES {
            warn("parse_str(): Input variables exceeded 1000. To increase the limit change max_input_vars in php.ini.");
            break;
        }
        let (name, value) = match memchr(b'=', pair) {
            Some(at) => (&pair[..at], urldecode(&pair[at + 1..])),
            None => (pair, Vec::new()),
        };
        let mut name = urldecode(name);
        name.truncate(memchr(0, &name).unwrap_or(name.len()));
        register(&mut variables, name, Mixed::text(&value));
    }

    variables
}

/// The variables of a request's `cookie` header, as PHP reads `$_COOKIE`: the first of a plain name stays.
pub fn cookies(header: &[u8], warn: &mut Warn<'_>) -> Array {
    let mut cookies = Array::new();
    let pairs = header.split(|&byte| byte == b';').map(|pair| pair.trim_ascii_start());
    for (count, pair) in pairs.filter(|pair| !matches!(pair.first(), None | Some(b'='))).enumerate() {
        if count == MOST_VARIABLES {
            warn("Input variables exceeded 1000. To increase the limit change max_input_vars in php.ini.");
            break;
        }
        let (name, value) = match memchr(b'=', pair) {
            Some(at) => (&pair[..at], rawurldecode(&pair[at + 1..])),
            None => (pair, Vec::new()),
        };
        let value = Mixed::text(&value);
        if name.contains(&b'[') {
            register(&mut cookies, name.to_vec(), value);
            continue;
        }
        let mut read = Array::new();
        register(&mut read, name.to_vec(), value);
        for (key, value) in &read {
            if cookies.get(&key).is_none() {
                cookies.insert(key, value);
            }
        }
    }

    cookies
}

/// `php_register_variable_ex`: puts `value` where a name such as `a[b][]` says.
pub fn register(variables: &mut Array, mut name: Vec<u8>, value: Mixed) {
    let spaces = name.iter().take_while(|&&byte| byte == b' ').count();
    name.drain(..spaces);
    // The name as it was given, as far as a forbidden prefix reaches.
    let mut start_of_name = [0; 9];
    for (kept, &byte) in start_of_name.iter_mut().zip(&name) {
        *kept = byte;
    }
    let given = &start_of_name[..];
    let opening = memchr(b'[', &name);
    let length = opening.unwrap_or(name.len());
    for byte in &mut name[..length] {
        if matches!(byte, b' ' | b'.') {
            *byte = b'_';
        }
    }
    if length == 0 {
        return;
    }
    let Some(opening) = opening else {
        put(variables, Some(&name), given, value);
        return;
    };
    // The keys the brackets name, `None` for `[]`.
    let mut path: Vec<Option<&[u8]>> = Vec::new();
    let mut unclosed = None;
    let mut at = opening;
    loop {
        if path.len() == DEEPEST {
            variables.remove(&key_of(&Text::of(&name[..length])));
            return;
        }
        at += 1;
        let start = at;
        if name.get(at).is_some_and(|&byte| byte == b' ' || (9..=13).contains(&byte)) {
            at += 1;
        }
        if name.get(at) == Some(&b']') {
            path.push(None);
        } else {
            let Some(closing) = name.get(at..).and_then(|rest| memchr(b']', rest)) else {
                unclosed = Some(start);
                break;
            };
            at += closing;
            path.push(Some(&name[start..at]));
        }
        at += 1;
        if name.get(at) != Some(&b'[') {
            break;
        }
    }
    // A `[` with no `]` is part of the first name, and nothing to a deeper one.
    let mut first = Cow::Borrowed(&name[..length]);
    if let Some(start) = unclosed
        && path.is_empty()
    {
        let first = first.to_mut();
        first.push(b'_');
        first.extend(name[start..].iter().map(|&byte| if matches!(byte, b' ' | b'.' | b'[') { b'_' } else { byte }));
    }
    descend(variables, Some(&first), &path, given, value);
}

fn forbidden(name: &[u8], given: &[u8]) -> bool {
    [b"__Host-".as_slice(), b"__Secure-"].iter().any(|prefix| name.starts_with(prefix) && !given.starts_with(prefix))
}

fn put(table: &mut Array, key: Option<&[u8]>, given: &[u8], value: Mixed) {
    match key {
        None => table.push(value),
        Some(key) if forbidden(key, given) => {}
        Some(key) => table.insert(key_of(&Text::of(key)), value),
    }
}

/// Puts `value` under `key` and then the keys of `path`, making each array on the way.
fn descend(table: &mut Array, key: Option<&[u8]>, path: &[Option<&[u8]>], given: &[u8], value: Mixed) {
    let Some((&next, path)) = path.split_first() else {
        put(table, key, given, value);
        return;
    };
    let Some(key) = key else {
        let mut child = Array::new();
        descend(&mut child, next, path, given, value);
        table.push(Mixed::Array(child));
        return;
    };
    if forbidden(key, given) {
        return;
    }
    let key = key_of(&Text::of(key));
    let mut child = match table.get(&key) {
        Some(Mixed::Array(child)) => {
            // The table lets go of the array, so it changes in place.
            table.insert(key.clone(), Mixed::Null);
            child
        }
        _ => Array::new(),
    };
    descend(&mut child, next, path, given, value);
    table.insert(key, Mixed::Array(child));
}
