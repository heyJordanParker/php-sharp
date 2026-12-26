//! The encoded words of RFC 2047, as `mb_encode_mimeheader` and `mb_decode_mimeheader` of
//! ext/mbstring/mbstring.c write and read them.

use std::ffi::c_uint;

use super::Encoding;
use super::LANGUAGES;
use super::Output;
use super::SUBSTITUTE_CHAR;
use super::ValueError;
use super::constant;
use super::convert;
use super::lookup;
use super::mb_language;
use super::printed;
use super::settings;
use super::sharp_mb_buf_new;
use super::sharp_mb_ended;
use super::taken;
use super::unknown;
use super::utf8;

/// How many code points are held at once.
const HELD: usize = 90;

/// The least room `to_wchar` decodes into.
const LEAST: usize = 5;

/// The text to encode, decoded as far as there is room.
struct Input<'text> {
    text: &'text [u8],
    encoding: &'static Encoding,
    state: c_uint,
}

impl Input<'_> {
    fn read(&mut self, onto: &mut [u32]) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        let (mut at, mut left) = (self.text.as_ptr(), self.text.len());
        // SAFETY: the decoder reads at most `left` bytes and writes at most `onto.len()` code points.
        let read = unsafe {
            (self.encoding.to_wchar)(&raw mut at, &raw mut left, onto.as_mut_ptr(), onto.len(), &raw mut self.state)
        };
        self.text = &self.text[self.text.len() - left..];

        read
    }
}

/// What the header holds so far.
struct Header<'call> {
    written: Vec<u8>,
    line_start: usize,
    indent: usize,
    linefeed: &'call [u8],
}

impl Header<'_> {
    fn on_line(&self) -> usize {
        self.written.len() - self.line_start + self.indent
    }

    fn broken(&mut self) {
        self.written.extend_from_slice(self.linefeed);
        self.written.push(b' ');
        self.indent = 0;
        self.line_start = self.written.len();
    }

    /// Adds the code points as the bytes they are.
    fn plain(&mut self, codes: &[u32]) {
        self.written.extend(codes.iter().map(|&code| code as u8));
    }
}

/// Where the plain part of a header ends: the code points from `from` to `end` still need encoding.
struct Rest {
    from: usize,
    end: usize,
}

/// Writes the words that stay as they are, up to the first that needs encoding.
fn plain(header: &mut Header<'_>, input: &mut Input<'_>, held: &mut [u32; HELD], name: usize) -> Option<Rest> {
    let space = u32::from(' ');
    let mut offset = 0;
    while !input.text.is_empty() {
        let end = offset + input.read(&mut held[offset..]);
        let (mut at, mut word) = (0, 0);
        let mut needed = false;
        while at < end && held[at] == space && at - word <= 74 {
            at += 1;
        }
        while at < end {
            let code = held[at];
            at += 1;
            let special = !(0x20..=0x7E).contains(&code) || matches!(char::from_u32(code), Some('?' | '=' | '_'));
            if special || (code == space && at - word > 74) {
                needed = true;
                break;
            }
            if code == space {
                if header.written.len() - header.line_start + (at - word) + header.indent > 75 {
                    header.broken();
                } else if !header.written.is_empty() {
                    header.written.push(b' ');
                }
                header.plain(&held[word..at - 1]);
                word = at;
                while at < end && held[at] == space {
                    at += 1;
                }
            }
        }
        if !needed {
            if input.text.is_empty() {
                if word < end && !header.written.is_empty() {
                    if header.written.len() - header.line_start + (at - word) + header.indent > 74 {
                        header.written.extend_from_slice(header.linefeed);
                    }
                    header.written.push(b' ');
                }
                header.plain(&held[word..end]);
                continue;
            }
            // A word too long to hold leaves no room to read on, so it is encoded.
            if word >= LEAST {
                offset = end - word;
                held.copy_within(word..end, 0);
                continue;
            }
        }
        if header.on_line() + name > 55 {
            header.broken();
        } else if !header.written.is_empty() {
            header.written.push(b' ');
        }

        return Some(Rest { from: word, end });
    }

    None
}

/// The bytes `Q` writes as `=` and two digits, below 0x80.
fn quoted_needs(byte: u8) -> bool {
    !byte.is_ascii()
        || byte <= b' '
        || byte == 0x7F
        || byte.is_ascii_digit()
        || b"\"#$%&'(),.:;<=>?@[\\]^_`{|}~".contains(&byte)
}

fn transfer_size(bytes: &[u8], base64: bool) -> usize {
    if base64 {
        bytes.len().div_ceil(3) * 4
    } else {
        bytes.iter().map(|&byte| if quoted_needs(byte) { 3 } else { 1 }).sum()
    }
}

fn transfer(bytes: &[u8], base64: bool, onto: &mut Vec<u8>) {
    if base64 {
        onto.extend_from_slice(&crate::base64::base64_encode(bytes));
        return;
    }
    for &byte in bytes {
        if quoted_needs(byte) {
            let digit = |digit: u8| b"0123456789ABCDEF"[usize::from(digit)];
            onto.extend([b'=', digit(byte >> 4), digit(byte & 15)]);
        } else {
            onto.push(byte);
        }
    }
}

/// Writes the rest of the text as encoded words, one a line.
fn encode(
    header: &mut Header<'_>,
    input: &mut Input<'_>,
    held: &mut [u32; HELD],
    rest: Rest,
    outcode: &Encoding,
    base64: bool,
) {
    // SAFETY: the buffer is freed by `finish`.
    let mut word = Output { buffer: unsafe { sharp_mb_buf_new(input.text.len(), u32::from('?'), SUBSTITUTE_CHAR) } };
    let (mut at, mut end) = (rest.from, rest.end);
    let mut offset = end - at;
    let mut refill = HELD - offset >= LEAST;
    if refill {
        held.copy_within(at..end, 0);
    }
    loop {
        if refill {
            end = offset + input.read(&mut held[offset..]);
            at = 0;
        }
        header.written.extend_from_slice(b"=?");
        header.written.extend_from_slice(constant(outcode.mime_name));
        header.written.extend_from_slice(if base64 { b"?B?" } else { b"?Q?" });
        let room = 73usize.wrapping_sub(header.indent).wrapping_sub(header.written.len() - header.line_start);
        let mut count = 12;
        loop {
            let before = word.mark();
            count = count.min(end - at);
            word.write(outcode, &mut held[at..at + count], false);
            let fed = word.mark();
            word.write(outcode, &mut [], true);
            if transfer_size(word.bytes(), base64) <= room || (count == 1 && before.0 == 0) {
                at += count;
                if at == end {
                    transfer(word.bytes(), base64, &mut header.written);
                    header.written.extend_from_slice(b"?=");
                    drop(word.finish());

                    return;
                }
                word.rewind(fed);
            } else {
                word.rewind(before);
                if count == 1 {
                    break;
                }
                count = (count >> 1).max(1);
            }
        }
        word.write(outcode, &mut [], true);
        transfer(word.bytes(), base64, &mut header.written);
        word.rewind((0, 0));
        header.written.extend_from_slice(b"?=");
        header.indent = 0;
        if input.text.is_empty() && at >= end {
            break;
        }
        header.written.extend_from_slice(header.linefeed);
        header.written.push(b' ');
        header.line_start = header.written.len();
        offset = end - at;
        refill = !input.text.is_empty() && HELD - offset >= LEAST;
        if refill {
            held.copy_within(at..end, 0);
        }
    }
    drop(word.finish());
}

/// The charset each language sends mail in, and whether its header is base64, by `LANGUAGES`' order.
const MAIL: [(&str, bool); 12] = [
    ("UTF-8", true),
    ("ISO-2022-JP", true),
    ("ISO-2022-KR", true),
    ("HZ", true),
    ("BIG-5", true),
    ("ISO-8859-1", false),
    ("ISO-8859-15", false),
    ("KOI8-R", false),
    ("KOI8-U", false),
    ("ArmSCII-8", false),
    ("ISO-8859-9", false),
    ("UTF-8", true),
];

/// PHP's `mb_encode_mimeheader`: the text of the internal encoding as a header of RFC 2047.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a charset PHP does not know or cannot write in a header.
pub fn mb_encode_mimeheader(
    text: &[u8],
    charset: Option<&[u8]>,
    transfer_encoding: &[u8],
    linefeed: &[u8],
    indent: i64,
) -> Result<Vec<u8>, ValueError> {
    let language = mb_language();
    let (mail, mut base64) =
        LANGUAGES.iter().zip(MAIL).find(|(held, _)| held.0 == language).map_or(("UTF-8", true), |(_, mail)| mail);
    let name = charset.unwrap_or(mail.as_bytes());
    let Some(outcode) = lookup(name) else {
        return Err(unknown("mb_encode_mimeheader", 2, "charset", name));
    };
    let mime = (!outcode.mime_name.is_null()).then(|| constant(outcode.mime_name)).unwrap_or_default();
    if mime.is_empty() || constant(outcode.name) == b"Quoted-Printable" {
        return Err(ValueError(format!(
            "mb_encode_mimeheader(): Argument #2 ($charset) \"{}\" cannot be used for MIME header encoding",
            printed(name)
        )));
    }
    if matches!(transfer_encoding.first(), Some(b'q' | b'Q')) {
        base64 = false;
    }
    let incode = settings().internal.unwrap_or_else(utf8);
    let mut held = [0; HELD];
    let mut leading = true;
    let mut whole = Input { text, encoding: incode, state: 0 };
    let mut as_it_is = true;
    while as_it_is && !whole.text.is_empty() {
        let read = whole.read(&mut held);
        as_it_is = held[..read].iter().all(|&code| {
            leading &= code == u32::from(' ');
            leading || ((0x21..=0x7E).contains(&code) && !matches!(char::from_u32(code), Some('=' | '?' | '_')))
        });
    }
    if as_it_is {
        return Ok(text.to_vec());
    }
    let linefeed = &linefeed[..linefeed.len().min(8)];
    let linefeed = linefeed.split(|&byte| byte == 0).next().unwrap_or_default();
    let indent = usize::try_from(indent).ok().filter(|&indent| indent < 74).unwrap_or_default();
    let mut header = Header { written: Vec::with_capacity(text.len()), line_start: 0, indent, linefeed };
    let mut input = Input { text, encoding: incode, state: 0 };
    if let Some(rest) = plain(&mut header, &mut input, &mut held, mime.len()) {
        encode(&mut header, &mut input, &mut held, rest, outcode, base64);
    }

    Ok(header.written)
}

/// PHP's `mb_decode_mimeheader`: a header with the encoded words of RFC 2047, in the internal encoding.
#[must_use]
pub fn mb_decode_mimeheader(header: &[u8]) -> Vec<u8> {
    let white = |byte: u8| matches!(byte, b'\n' | b'\r' | b'\t' | b' ');
    let byte = |at: usize| header.get(at).copied().unwrap_or(0);
    // The header as UTF-8, which one pass then writes in the internal encoding.
    let mut decoded = Vec::with_capacity(header.len());
    let (mut at, mut space_pending) = (0, false);
    while at < header.len() {
        if byte(at) == b'='
            && byte(at + 1) == b'?'
            && header.len() - at >= 6
            && let Some(end) = encoded_word(&header[at..], &mut decoded)
        {
            at += end;
            let spaced = white(byte(at)) && at < header.len();
            while at < header.len() && white(byte(at)) {
                at += 1;
            }
            // A space comes out only where no encoded word follows it.
            space_pending = spaced;
            continue;
        }
        if space_pending {
            decoded.push(b' ');
            space_pending = false;
        }
        if !matches!(byte(at), b'\n' | b'\r') {
            let rest = &header[at + 1..];
            let length = 1 + rest.iter().position(|held| matches!(held, b'=' | b'\n' | b'\r')).unwrap_or(rest.len());
            let ascii = |&held: &u8| if held.is_ascii() { held } else { b'?' };
            decoded.extend(header[at..at + length].iter().map(ascii));
            at += length;
        }
        if matches!(byte(at), b'\n' | b'\r') && at < header.len() {
            while at < header.len() && white(byte(at)) {
                at += 1;
            }
            // PHP's run of white space at the end is no space.
            if at < header.len() {
                decoded.push(b' ');
            }
        }
    }
    let internal = settings().internal.unwrap_or_else(utf8);

    if decoded.is_empty() {
        // SAFETY: the function reads the encoding alone, and gives a new string.
        return taken(unsafe { sharp_mb_ended(internal) });
    }

    convert(&decoded, utf8(), internal, SUBSTITUTE_CHAR, u32::from('?')).0
}

/// Decodes the encoded word `text` starts with onto `decoded`, and answers its length, or nothing where it is no
/// encoded word.
fn encoded_word(text: &[u8], decoded: &mut Vec<u8>) -> Option<usize> {
    let named = text.get(2..)?;
    let charset = &named[..named.iter().position(|&byte| byte == b'?')?];
    let scheme = 2 + charset.len() + 1;
    if text.get(scheme + 1) != Some(&b'?') {
        return None;
    }
    let incode = lookup(charset)?;
    let start = scheme + 2;
    let body = text.get(start..)?;
    let end = match memchr::memmem::find(body, b"?=") {
        Some(found) => start + found,
        // PHP takes a last `?` as the end of a word that has none.
        None if body.last() == Some(&b'?') => text.len() - 1,
        None => text.len(),
    };
    let held = &text[start..end];
    let bytes = match text.get(scheme)? {
        b'q' | b'Q' => quoted(held),
        b'b' | b'B' => based(held),
        _ => return None,
    };
    decoded.extend(convert(&bytes, incode, utf8(), SUBSTITUTE_CHAR, u32::from('?')).0);

    Some((end + 2).min(text.len()))
}

/// The bytes of a `Q` word.
fn quoted(held: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(held.len());
    let mut at = 0;
    while let Some(&byte) = held.get(at) {
        at += 1;
        if byte == b'_' {
            bytes.push(b' ');
            continue;
        }
        if byte == b'='
            && let (Some(&first), Some(&second)) = (held.get(at), held.get(at + 1))
        {
            at += 2;
            let digit = |byte: u8| char::from(byte).to_digit(16);
            if let (Some(high), Some(low)) = (digit(first), digit(second)) {
                bytes.push((high * 16 + low) as u8);
                continue;
            }
            if first == b'\r' {
                if second != b'\n' {
                    at -= 1;
                }
                continue;
            }
            if first == b'\n' {
                at -= 1;
                continue;
            }
        }
        bytes.push(byte);
    }

    bytes
}

/// The bytes of a `B` word, a `?` for each byte that is no base64.
fn based(held: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(held.len());
    let (mut bits, mut cache) = (0, 0u32);
    for &byte in held {
        let digit = match byte {
            b'\r' | b'\n' | b' ' | b'\t' | b'=' => continue,
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => {
                bytes.push(b'?');
                continue;
            }
        };
        bits += 6;
        cache = (cache << 6) | u32::from(digit);
        if bits == 24 {
            bytes.extend([(cache >> 16) as u8, (cache >> 8) as u8, cache as u8]);
            (bits, cache) = (0, 0);
        }
    }
    if bits == 18 {
        bytes.extend([(cache >> 10) as u8, (cache >> 2) as u8]);
    } else if bits == 12 {
        bytes.push((cache >> 4) as u8);
    }

    bytes
}
