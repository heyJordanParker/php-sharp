//! Regular expressions, which the browser's own engine matches: `regex` of page.js writes a pattern as JavaScript does.

use crate::Warn;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Matches the pattern, delimiters and modifiers among it, at the first place of the text or at every one, and gives
    /// how many bytes the answer takes, for `read`. See [`found`].
    fn regex(pattern: *const u8, pattern_length: usize, text: *const u8, length: usize, every: u32) -> usize;
    fn read(into: *mut u8);
}

#[derive(Debug, Clone)]
pub struct Group<'text> {
    pub name: Option<Vec<u8>>,
    pub value: Option<&'text [u8]>,
}

#[derive(Debug)]
pub struct Matches<'text> {
    pub groups: Vec<Group<'text>>,
    pub mark: Option<Vec<u8>>,
}

/// The bytes of each match and each of its groups, from and to, or none for a group that matched nothing.
type Places = Vec<Option<(usize, usize)>>;

/// The name of each group, and each match. An answer is 32-bit numbers: the count of groups, the length of each one's
/// name with the name's letters as a number each, and the two ends of each group of each match. -1 is none.
fn found(pattern: &[u8], text: &[u8], every: bool) -> Result<(Vec<Option<Vec<u8>>>, Vec<Places>), ()> {
    // SAFETY: the browser reads both before the call returns.
    let length = unsafe { regex(pattern.as_ptr(), pattern.len(), text.as_ptr(), text.len(), every.into()) };
    if length == 0 {
        return Err(());
    }
    let mut answer: Vec<i32> = vec![0; length / 4];
    // SAFETY: the browser writes the bytes it counted, whole numbers of 4 bytes.
    unsafe { read(answer.as_mut_ptr().cast()) };
    let mut numbers = answer.into_iter();
    let groups = numbers.next().unwrap_or_default();
    let names = (0..groups).map(|_| {
        let length = numbers.next().unwrap_or(-1);

        (length >= 0).then(|| numbers.by_ref().take(length as usize).map(|letter| letter as u8).collect())
    });
    let names: Vec<Option<Vec<u8>>> = names.collect();
    let ends: Vec<i32> = numbers.collect();
    let matches = ends.chunks_exact(names.len().max(1) * 2).map(|one| {
        let places = one.chunks_exact(2).map(|ends| (ends[0] >= 0).then_some((ends[0] as usize, ends[1] as usize)));

        places.collect()
    });
    let matches = matches.collect();

    Ok((names, matches))
}

fn shown<'text>(names: &[Option<Vec<u8>>], places: &Places, text: &'text [u8], all: bool) -> Matches<'text> {
    let last = places.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
    let count = if all { places.len() } else { last };
    let groups = names
        .iter()
        .zip(places)
        .take(count)
        .map(|(name, place)| Group { name: name.clone(), value: place.map(|(start, end)| &text[start..end]) });

    Matches { groups: groups.collect(), mark: None }
}

pub fn preg_match<'text>(pattern: &[u8], text: &'text [u8], _: &mut Warn<'_>) -> Result<Option<Matches<'text>>, ()> {
    let (names, matches) = found(pattern, text, false)?;

    Ok(matches.first().map(|places| shown(&names, places, text, false)))
}

pub fn preg_match_all<'text>(pattern: &[u8], text: &'text [u8], _: &mut Warn<'_>) -> Result<Vec<Matches<'text>>, ()> {
    let (names, matches) = found(pattern, text, true)?;

    Ok(matches.iter().map(|places| shown(&names, places, text, true)).collect())
}

pub fn preg_grep<'text>(
    pattern: &[u8],
    texts: &[&'text [u8]],
    _: &mut Warn<'_>,
) -> Result<(Vec<&'text [u8]>, i64), ()> {
    let mut kept = Vec::new();
    for text in texts {
        if !found(pattern, text, false)?.1.is_empty() {
            kept.push(*text);
        }
    }

    Ok((kept, 0))
}

pub fn preg_split<'text>(pattern: &[u8], text: &'text [u8], _: &mut Warn<'_>) -> Result<Vec<&'text [u8]>, ()> {
    let (_, matches) = found(pattern, text, true)?;
    let mut pieces = Vec::new();
    let mut from = 0;
    for (start, end) in matches.iter().filter_map(|places| *places.first()?) {
        // An empty match splits only between two characters.
        if start == end && (start == from || start == text.len()) {
            continue;
        }
        pieces.push(&text[from..start]);
        from = end;
    }
    pieces.push(&text[from..]);

    Ok(pieces)
}

pub fn preg_last_error() -> i64 {
    0
}

pub fn preg_last_error_msg(_: i64) -> &'static str {
    "No error"
}

/// PHP's `preg_quote`.
pub fn preg_quote(text: &[u8], delimiter: Option<&[u8]>) -> Vec<u8> {
    let delimiter = delimiter.and_then(|delimiter| delimiter.first().copied());
    let mut quoted = Vec::with_capacity(text.len());
    for &byte in text {
        if byte == 0 {
            quoted.extend_from_slice(b"\\000");
            continue;
        }
        if b".\\+*?[^]$(){}=!><|:-#".contains(&byte) || delimiter == Some(byte) {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }

    quoted
}

/// PHP's `preg_replace`, whose `replacement` names a group as `\\1`, `$1` or `${1}`.
pub fn preg_replace(
    pattern: &[u8],
    replacement: &[u8],
    text: &[u8],
    limit: i64,
    _: &mut Warn<'_>,
) -> Result<(Vec<u8>, i64), ()> {
    let (_, matches) = found(pattern, text, true)?;
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut written = Vec::with_capacity(text.len());
    let (mut from, mut count) = (0, 0);
    for places in matches.iter().take(most) {
        let Some(Some((start, end))) = places.first().copied() else { continue };
        written.extend_from_slice(&text[from..start]);
        let mut at = 0;
        while let Some(&byte) = replacement.get(at) {
            at += 1;
            let braced = byte == b'$' && replacement.get(at) == Some(&b'{');
            let digits = &replacement[(at + usize::from(braced)).min(replacement.len())..];
            let length = digits.iter().take(2).take_while(|digit| digit.is_ascii_digit()).count();
            if !matches!(byte, b'$' | b'\\') || length == 0 || braced && digits.get(length) != Some(&b'}') {
                written.push(byte);
                continue;
            }
            let group = digits[..length].iter().fold(0, |number, digit| number * 10 + usize::from(digit - b'0'));
            if let Some(Some((start, end))) = places.get(group) {
                written.extend_from_slice(&text[*start..*end]);
            }
            at += length + 2 * usize::from(braced);
        }
        from = end;
        count += 1;
    }
    written.extend_from_slice(&text[from..]);

    Ok((written, count))
}
