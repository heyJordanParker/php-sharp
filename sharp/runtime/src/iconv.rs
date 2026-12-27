//! ext/iconv's functions, over mbstring's converters. They answer as PHP's do on glibc, on every system.

use crate::mbstring;
use crate::mbstring::Encoding;

include!(concat!(env!("OUT_DIR"), "/transliterations.rs"));

/// The code point a converter gives for bytes that are no character.
const BROKEN: u32 = u32::MAX;

/// Why a conversion gives nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    /// An encoding is one the converters don't have.
    Encoding,
    /// A character is broken, or the target encoding can't hold it.
    Illegal,
    /// The text ends inside a character.
    Incomplete,
}

/// How glibc's encoding of a name writes its bytes, where it writes a mark of its byte order first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Marked {
    No,
    Two,
    Four,
}

#[derive(Clone, Copy)]
struct Charset {
    encoding: &'static Encoding,
    marked: Marked,
    transliterates: bool,
    ignores: bool,
}

/// The encoding glibc takes `name` for, with what `//TRANSLIT` and `//IGNORE` after it ask.
fn charset(name: &[u8]) -> Result<Charset, Failed> {
    let mut parts = name.split(|&byte| byte == b'/' || byte == b',');
    let mut upper = parts.next().unwrap_or_default().to_ascii_uppercase();
    let (mut transliterates, mut ignores) = (false, false);
    for part in parts {
        transliterates |= part.eq_ignore_ascii_case(b"TRANSLIT");
        ignores |= part.eq_ignore_ascii_case(b"IGNORE");
    }
    let mut marked = Marked::No;
    let named: &[u8] = match upper.as_slice() {
        b"" => b"UTF-8",
        b"UTF-16" | b"UTF16" | b"UNICODE" => {
            marked = Marked::Two;
            b"UTF-16LE"
        }
        b"UTF-32" | b"UTF32" => {
            marked = Marked::Four;
            b"UTF-32LE"
        }
        b"UCS-2" | b"UCS2" => b"UCS-2LE",
        b"UCS-4" | b"UCS4" => b"UCS-4BE",
        b"WCHAR_T" => b"UCS-4LE",
        _ => {
            for prefix in [b"ISO8859-".as_slice(), b"ISO_8859-", b"ISO8859_"] {
                if let Some(part) = upper.strip_prefix(prefix) {
                    upper = [b"ISO-8859-", part].concat();
                    break;
                }
            }
            &upper
        }
    };
    let encoding = mbstring::lookup(named).filter(|encoding| encoding.converts()).ok_or(Failed::Encoding)?;

    Ok(Charset { encoding, marked, transliterates, ignores })
}

/// Whether the text ends inside a character of the encoding.
fn truncated(text: &[u8], encoding: &Encoding) -> bool {
    if encoding.is(mbstring::utf8()) {
        let mut rest = text;
        while let Err(error) = std::str::from_utf8(rest) {
            let Some(length) = error.error_len() else {
                return true;
            };
            rest = &rest[error.valid_up_to() + length..];
        }

        return false;
    }
    if encoding.width() != 0 {
        return !text.len().is_multiple_of(encoding.width());
    }
    let Some(lengths) = encoding.lengths() else {
        return false;
    };
    let mut at = 0;
    while at < text.len() {
        at += usize::from(lengths[usize::from(text[at])]).max(1);
    }

    at > text.len()
}

/// The encoding and the text after a mark of byte order, where the text's encoding takes one.
fn unmarked(text: &[u8], from: Charset) -> (&'static Encoding, &[u8]) {
    let marks: &[(&[u8], &[u8])] = match from.marked {
        Marked::No => &[],
        Marked::Two => &[(b"\xff\xfe", b"UTF-16LE"), (b"\xfe\xff", b"UTF-16BE")],
        Marked::Four => &[(b"\xff\xfe\0\0", b"UTF-32LE"), (b"\0\0\xfe\xff", b"UTF-32BE")],
    };
    for (mark, named) in marks {
        if let (Some(rest), Some(found)) = (text.strip_prefix(*mark), mbstring::lookup(named)) {
            return (found, rest);
        }
    }

    (from.encoding, text)
}

/// The text's code points, with the encoding and the text they were read from.
fn decoded(text: &[u8], from: Charset) -> (Vec<u32>, &'static Encoding, &[u8]) {
    let (encoding, text) = unmarked(text, from);
    let mut codes = Vec::with_capacity(text.len());
    encoding.decode(text, |chunk, _| {
        codes.extend_from_slice(chunk);
        true
    });

    (codes, encoding, text)
}

/// Why the first broken character of a text is refused.
fn broken(codes: &[u32], place: usize, text: &[u8], encoding: &Encoding) -> Failed {
    if place + 1 == codes.len() && truncated(text, encoding) { Failed::Incomplete } else { Failed::Illegal }
}

/// What `//TRANSLIT` writes in place of a character: the euro sign's code as glibc and GNU libiconv write it, CLDR's
/// Latin to ASCII rule, or else what Unicode says it is made of, without its marks, or else `?`.
fn transliteration(code: u32) -> Vec<u32> {
    let listed = |code: u32| {
        let found = TRANSLITERATIONS.binary_search_by_key(&code, |&(from, _)| u32::from(from));

        found.ok().map(|place| TRANSLITERATIONS[place].1)
    };
    let euro = (code == u32::from('\u{20ac}')).then_some("EUR");
    if let Some(written) = euro.or_else(|| listed(code)) {
        return written.chars().map(u32::from).collect();
    }
    let mut parts = Vec::new();
    if let Some(character) = char::from_u32(code) {
        unicode_normalization::char::decompose_compatible(character, |part| {
            if part == character || unicode_normalization::char::is_combining_mark(part) {
                return;
            }
            match listed(u32::from(part)) {
                Some(written) => parts.extend(written.chars().map(u32::from)),
                None => parts.push(u32::from(part)),
            }
        });
    }
    if parts.is_empty() {
        parts.push(u32::from('?'));
    }

    parts
}

/// The bytes after the mark of byte order the encoding writes before any.
fn marked(bytes: Vec<u8>, to: Charset) -> Vec<u8> {
    let mark: &[u8] = match to.marked {
        Marked::Two if !bytes.is_empty() => b"\xff\xfe",
        Marked::Four if !bytes.is_empty() => b"\xff\xfe\0\0",
        _ => return bytes,
    };

    [mark, &bytes].concat()
}

/// PHP's `iconv`.
///
/// # Errors
///
/// Returns why PHP's gives `false`.
pub fn iconv(from: &[u8], to: &[u8], text: &[u8]) -> Result<Vec<u8>, Failed> {
    let (from, to) = (charset(from)?, charset(to)?);
    let ignores = to.ignores || from.ignores;
    // A text whose every character both encodings hold needs no look at one.
    let (encoding, unread) = unmarked(text, from);
    if let Some(converted) = mbstring::whole(unread, encoding, to.encoding) {
        return Ok(marked(converted, to));
    }
    let (codes, encoding, text) = decoded(text, from);
    let holds = |code: u32| !mbstring::encoded(&mut [code], to.encoding).is_empty();
    let mut kept = Vec::with_capacity(codes.len());
    for (place, &code) in codes.iter().enumerate() {
        if code == BROKEN {
            let why = broken(&codes, place, text, encoding);
            // As PHP does, what is left out is what more text follows.
            if !ignores || why == Failed::Incomplete || (place + 1 == codes.len() && truncated(text, encoding)) {
                return Err(why);
            }
        } else if holds(code) {
            kept.push(code);
        } else if to.transliterates {
            let written = transliteration(code);
            if written.iter().all(|&code| holds(code)) {
                kept.extend(written);
            } else {
                kept.push(u32::from('?'));
            }
        } else if !ignores {
            return Err(Failed::Illegal);
        }
    }

    Ok(marked(mbstring::encoded(&mut kept, to.encoding), to))
}

/// The code points of a text with no broken character.
fn characters(text: &[u8], from: Charset) -> Result<Vec<u32>, Failed> {
    let (codes, encoding, text) = decoded(text, from);

    match codes.iter().position(|&code| code == BROKEN) {
        Some(place) => Err(broken(&codes, place, text, encoding)),
        None => Ok(codes),
    }
}

/// PHP's `iconv_strlen`.
///
/// # Errors
///
/// Returns why PHP's gives `false`.
pub fn iconv_strlen(text: &[u8], encoding: &[u8]) -> Result<i64, Failed> {
    characters(text, charset(encoding)?).map(|codes| codes.len() as i64)
}

/// PHP's `iconv_substr`.
///
/// # Errors
///
/// Returns why PHP's gives `false`.
pub fn iconv_substr(text: &[u8], offset: i64, length: Option<i64>, encoding: &[u8]) -> Result<Vec<u8>, Failed> {
    let charset = charset(encoding)?;
    let codes = characters(text, charset)?;
    let total = codes.len() as i64;
    let offset = if offset < 0 { offset.saturating_add(total).max(0) } else { offset.min(total) };
    let length = length.unwrap_or(total);
    let length = if length < 0 { length.saturating_add(total - offset).max(0) } else { length.min(total - offset) };
    let start = offset as usize;

    let mut part = codes[start..start + length as usize].to_vec();

    Ok(marked(mbstring::encoded(&mut part, charset.encoding), charset))
}
