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
    /// A mime header's encoded word is not written as one.
    Malformed,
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

/// `ICONV_MIME_DECODE_STRICT`, which decodes only an encoded word that white space follows.
const STRICT: i64 = 1;
/// `ICONV_MIME_DECODE_CONTINUE_ON_ERROR`, which keeps what can't be decoded as it is written.
const CONTINUE: i64 = 2;

/// What the decoder of a mime header looks for next, ext/iconv's `scan_stat`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    Any,
    Question,
    Charset,
    Scheme,
    SchemeEnd,
    Encoded,
    Equals,
    LineFeed,
    Folded,
    AfterWord,
    Language,
    Space,
    Word,
}

/// ext/standard's decoder of quoted printable text, where `_` writes a space: nothing for a broken escape.
fn header_quoted(text: &[u8]) -> Option<Vec<u8>> {
    let byte = |at: usize| text.get(at).copied().unwrap_or(0);
    let hex = |byte: u8| char::from(byte).to_digit(16).and_then(|digit| u8::try_from(digit).ok());
    let mut written = Vec::with_capacity(text.len());
    let mut at = 0;
    while byte(at) != 0 {
        if byte(at) != b'=' {
            written.push(if byte(at) == b'_' { b' ' } else { byte(at) });
            at += 1;
            continue;
        }
        at += 1;
        if byte(at) == 0 {
            break;
        }
        if let Some(high) = hex(byte(at)) {
            written.push((high << 4) | hex(byte(at + 1))?);
            at += 2;
            continue;
        }
        // A soft line break: white space, then the end of the line.
        while matches!(byte(at), b' ' | b'\t') {
            if at + 1 >= text.len() {
                return None;
            }
            at += 1;
        }
        if !matches!(byte(at), b'\r' | b'\n') {
            return None;
        }
        at += if byte(at) == b'\r' && byte(at + 1) == b'\n' { 2 } else { 1 };
    }

    Some(written)
}

/// PHP's `iconv_mime_decode`: the header's first field, its encoded words written in the encoding `to`. It is
/// ext/iconv's `_php_iconv_mime_decode`, byte for byte.
///
/// # Errors
///
/// Gives why nothing is decoded.
pub fn iconv_mime_decode(text: &[u8], mode: i64, to: &[u8]) -> Result<Vec<u8>, Failed> {
    iconv(b"ASCII", to, b"")?;
    let (strict, goes_on) = (mode & STRICT != 0, mode & CONTINUE != 0);
    let mut out = Vec::new();
    // Bytes of the header itself, which are ASCII.
    let plain = |out: &mut Vec<u8>, bytes: &[u8]| {
        out.extend(iconv(b"ASCII", to, bytes)?);
        Ok::<(), Failed>(())
    };
    let after_word = if strict { Scan::Word } else { Scan::Any };
    let mut scan = Scan::Any;
    let mut from: Vec<u8> = Vec::new();
    let mut charset_at = 0;
    let mut encoded_at = 0;
    let mut encoded_length = 0;
    let mut word: Option<usize> = None;
    let mut spaces: Option<usize> = None;
    let mut base64 = true;
    let mut at = 0;
    let mut left = text.len();
    while left > 0 {
        let byte = text.get(at).copied().unwrap_or(0);
        let start = word.unwrap_or(at);
        // The encoded word so far, this byte included, which stands as written where it can't be decoded.
        let written = |at: usize| text.get(start..(at + 1).min(text.len())).unwrap_or_default();
        let since = |from: usize, to: usize| text.get(from..to.min(text.len())).unwrap_or_default();
        match scan {
            Scan::Any => match byte {
                b'\r' => scan = Scan::LineFeed,
                b'\n' => scan = Scan::Folded,
                b'=' => {
                    word = Some(at);
                    scan = Scan::Question;
                }
                b' ' | b'\t' => {
                    spaces = Some(at);
                    scan = Scan::Space;
                }
                _ => {
                    if let Err(why) = plain(&mut out, &[byte])
                        && !goes_on
                    {
                        return Err(why);
                    }
                    word = None;
                    scan = after_word;
                }
            },
            Scan::Question => {
                if byte == b'?' {
                    charset_at = at + 1;
                    scan = Scan::Charset;
                } else {
                    // A line's end is read again, as what ends the line.
                    let ends = matches!(byte, b'\r' | b'\n');
                    let held = if ends { since(start, at) } else { written(at) };
                    plain(&mut out, held)?;
                    word = None;
                    scan = after_word;
                    if ends {
                        left -= 1;
                        continue;
                    }
                }
            }
            Scan::Charset => match byte {
                b'\r' | b'\n' => {
                    plain(&mut out, b"=?")?;
                    plain(&mut out, since(charset_at, at))?;
                    scan = after_word;
                    left -= 1;
                    continue;
                }
                b'?' | b'*' => {
                    scan = if byte == b'?' { Scan::Scheme } else { Scan::Language };
                    let name = since(charset_at, at);
                    if name.len() > 79 {
                        if !goes_on {
                            return Err(Failed::Malformed);
                        }
                        plain(&mut out, written(at))?;
                        word = None;
                        scan = after_word;
                    } else if let Err(why) = iconv(name, to, b"") {
                        if !goes_on {
                            return Err(why);
                        }
                        // The word of an unknown encoding is kept whole, to the `?=` that ends it.
                        let mut marks = 2;
                        while marks > 0 && left > 1 {
                            at += 1;
                            if text.get(at) == Some(&b'?') {
                                marks -= 1;
                            }
                            left -= 1;
                        }
                        if text.get(at + 1) == Some(&b'=') {
                            at += 1;
                            if left > 1 {
                                left -= 1;
                            }
                        }
                        plain(&mut out, written(at))?;
                        scan = Scan::Word;
                    } else {
                        from = name.to_vec();
                    }
                }
                _ => {}
            },
            Scan::Scheme => match byte {
                b'b' | b'B' | b'q' | b'Q' => {
                    base64 = matches!(byte, b'b' | b'B');
                    scan = Scan::SchemeEnd;
                }
                _ if goes_on => {
                    plain(&mut out, written(at))?;
                    word = None;
                    scan = after_word;
                }
                _ => return Err(Failed::Malformed),
            },
            Scan::SchemeEnd | Scan::Equals if byte != (if scan == Scan::Equals { b'=' } else { b'?' }) => {
                if !goes_on {
                    return Err(Failed::Malformed);
                }
                plain(&mut out, written(at))?;
                word = None;
                scan = after_word;
            }
            Scan::SchemeEnd => {
                encoded_at = at + 1;
                scan = Scan::Encoded;
            }
            Scan::Encoded => {
                if byte == b'?' {
                    encoded_length = at - encoded_at;
                    scan = Scan::Equals;
                }
            }
            Scan::LineFeed => {
                if byte == b'\n' {
                    scan = Scan::Folded;
                } else {
                    plain(&mut out, b"\r")?;
                    let _ = plain(&mut out, &[byte]);
                    scan = Scan::Any;
                }
            }
            Scan::Folded => {
                if !matches!(byte, b' ' | b'\t') {
                    // The next field starts here.
                    break;
                }
                if word.is_none() {
                    plain(&mut out, b" ")?;
                }
                spaces = None;
                scan = Scan::Space;
            }
            Scan::Equals | Scan::AfterWord => {
                // The `=` that ends the last word of the text is decoded at once.
                let last = scan == Scan::Equals && left == 1;
                if scan == Scan::Equals && !last {
                    scan = Scan::AfterWord;
                } else if !last && strict && !matches!(byte, b'\r' | b'\n' | b' ' | b'\t') {
                    plain(&mut out, written(at))?;
                    scan = Scan::Word;
                } else {
                    let encoded = since(encoded_at, encoded_at + encoded_length);
                    let decoded = if base64 { crate::base64::base64_decode(encoded) } else { header_quoted(encoded) };
                    match decoded {
                        None if goes_on => {
                            plain(&mut out, written(at))?;
                            word = None;
                            scan = after_word;
                        }
                        None => return Err(Failed::Malformed),
                        Some(decoded) => {
                            match iconv(&from, to, &decoded) {
                                Ok(converted) => out.extend(converted),
                                Err(why) if !goes_on => return Err(why),
                                Err(_) => {
                                    plain(&mut out, since(start, at))?;
                                    word = None;
                                }
                            }
                            if last {
                                scan = Scan::Any;
                            } else {
                                match byte {
                                    b'\r' => scan = Scan::LineFeed,
                                    b'\n' => scan = Scan::Folded,
                                    b'=' => scan = Scan::Question,
                                    b' ' | b'\t' => {
                                        spaces = Some(at);
                                        scan = Scan::Space;
                                    }
                                    _ => {
                                        let _ = plain(&mut out, &[byte]);
                                        scan = Scan::Word;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Scan::Language => {
                if byte == b'?' {
                    scan = Scan::Scheme;
                }
            }
            Scan::Space => match byte {
                b'\r' => scan = Scan::LineFeed,
                b'\n' => scan = Scan::Folded,
                b'=' => {
                    // White space between two encoded words is left out.
                    if let Some(from) = spaces.filter(|_| word.is_none()) {
                        let _ = plain(&mut out, since(from, at));
                        spaces = None;
                    }
                    word = Some(at);
                    scan = Scan::Question;
                }
                b' ' | b'\t' => {}
                _ => {
                    if let Some(from) = spaces.take() {
                        let _ = plain(&mut out, since(from, at));
                    }
                    let _ = plain(&mut out, &[byte]);
                    word = None;
                    scan = after_word;
                }
            },
            Scan::Word => match byte {
                b'\r' => scan = Scan::LineFeed,
                b'\n' => scan = Scan::Folded,
                b' ' | b'\t' => {
                    spaces = Some(at);
                    scan = Scan::Space;
                }
                b'=' if !strict => {
                    word = Some(at);
                    scan = Scan::Question;
                }
                _ => {
                    let _ = plain(&mut out, &[byte]);
                }
            },
        }
        left -= 1;
        at += 1;
    }
    if !matches!(scan, Scan::Any | Scan::Folded | Scan::Space | Scan::Word) {
        if !goes_on {
            return Err(Failed::Malformed);
        }
        if scan == Scan::Question {
            let _ = plain(&mut out, b"=");
        }
    }

    Ok(out)
}
