//! PHP's `htmlspecialchars` and its opposite, of UTF-8 text.

use std::borrow::Cow;

use crate::Warn;

pub fn htmlspecialchars<'text>(
    text: &'text [u8],
    _: i64,
    _: Option<&[u8]>,
    _: bool,
    _: &mut Warn<'_>,
) -> Cow<'text, [u8]> {
    if !text.iter().any(|byte| matches!(byte, b'&' | b'<' | b'>' | b'"' | b'\'')) {
        return Cow::Borrowed(text);
    }
    let mut written = Vec::with_capacity(text.len() + 16);
    for &byte in text {
        match byte {
            b'&' => written.extend_from_slice(b"&amp;"),
            b'<' => written.extend_from_slice(b"&lt;"),
            b'>' => written.extend_from_slice(b"&gt;"),
            b'"' => written.extend_from_slice(b"&quot;"),
            b'\'' => written.extend_from_slice(b"&#039;"),
            _ => written.push(byte),
        }
    }

    Cow::Owned(written)
}

pub fn htmlspecialchars_decode(_: &[u8], _: i64) -> Cow<'_, [u8]> {
    Cow::Owned(crate::outside::html_reading::decode())
}

pub fn html_entity_decode<'text>(_: &'text [u8], _: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Cow<'text, [u8]> {
    Cow::Owned(crate::outside::html_reading::decode())
}

/// One character of UTF-8 text at `at`, or none where the bytes are none, and where the next one starts.
pub(crate) fn utf8_char(text: &[u8], at: usize) -> (Option<u32>, usize) {
    let end = (at + 4).min(text.len());
    let first = text[at..end].utf8_chunks().next().and_then(|chunk| chunk.valid().chars().next());

    first.map_or((None, at + 1), |found| (Some(u32::from(found)), at + found.len_utf8()))
}
