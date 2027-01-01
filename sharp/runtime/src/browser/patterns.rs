//! Regular expressions, which the browser has an engine for. `page.js` writes a pattern as JavaScript does and finds its
//! matches, and a pattern JavaScript can't read fails as one PHP can't.

use std::cell::Cell;
use std::mem::ManuallyDrop;

use super::tasks;
use crate::mixed::Mixed;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Writes the matches of the pattern in the text, the first one or all, as [`Found`] reads them, and gives false
    /// where the pattern can't be read.
    safe fn find(pattern: *const u8, length: usize, text: *const u8, size: usize, all: bool) -> bool;
}

type Taken = ManuallyDrop<Text>;

thread_local! {
    static GROUPS: Cell<Option<Keyed>> = const { Cell::new(None) };
    static SETS: Cell<Option<List<Keyed>>> = const { Cell::new(None) };
    static REPLACED: Cell<i64> = const { Cell::new(0) };
}

/// A match: where it starts and ends, then its groups, each with its name.
struct Match {
    at: (usize, usize),
    groups: Vec<(Text, Option<Text>)>,
}

/// What the browser wrote of the matches, each number in four bytes.
struct Found<'text>(&'text [u8]);

impl Found<'_> {
    fn number(&mut self) -> Option<usize> {
        let (number, rest) = self.0.split_first_chunk()?;
        self.0 = rest;

        usize::try_from(i32::from_le_bytes(*number)).ok()
    }

    fn text(&mut self) -> Option<Text> {
        let (text, rest) = self.number().map(|length| self.0.split_at(length))?;
        self.0 = rest;

        Some(Text::copied(text))
    }
}

fn matches(pattern: &[u8], text: &[u8], all: bool) -> Option<Vec<Match>> {
    if !find(pattern.as_ptr(), pattern.len(), text.as_ptr(), text.len(), all) {
        return None;
    }
    let written = tasks::reserved();
    let mut found = Found(&written);
    let mut matches = Vec::new();
    while let Some(start) = found.number() {
        let (end, count) = (found.number()?, found.number()?);
        let groups = (0..count).filter_map(|_| Some((found.text()?, found.text()))).collect();
        matches.push(Match { at: (start, end), groups });
    }

    Some(matches)
}

/// A match as PHP's `$matches` holds it: each group under its name and its number.
fn held(found: &Match) -> Keyed {
    let mut groups = Keyed::new(true);
    for (number, (name, value)) in (0..).zip(&found.groups) {
        let text = || Mixed::String(value.clone().unwrap_or_else(|| Text::new(Vec::new()))).into_slot();
        if !name.is_empty() {
            groups.put(Key::Text(name.clone()), text());
        }
        groups.put(Key::Word(number), text());
    }

    groups
}

/// Whether the pattern matches, or nothing where it can't be read.
pub(super) fn test(pattern: &[u8], text: &[u8]) -> Option<bool> {
    matches(pattern, text, false).map(|found| !found.is_empty())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_match(pattern: Taken, subject: Taken) -> i64 {
    matches(&pattern, &subject, false).map_or(-1, |found| found.len() as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_match_groups(pattern: Taken, subject: Taken) -> i64 {
    let found = matches(&pattern, &subject, false);
    GROUPS.set(found.as_ref().and_then(|found| found.first()).map(held));

    found.map_or(-1, |found| found.len() as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_matched() -> Keyed {
    GROUPS.take().unwrap_or_else(|| Keyed::new(true))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_match_sets(pattern: Taken, subject: Taken) -> i64 {
    let found = matches(&pattern, &subject, true);
    SETS.set(found.as_ref().map(|found| List::new(found.iter().map(held).collect())));

    found.map_or(-1, |found| found.len() as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_sets() -> List<Keyed> {
    SETS.take().unwrap_or_else(|| List::new(Vec::new()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_split(pattern: Taken, subject: Taken) -> Option<List<Text>> {
    let mut from = 0;
    let mut parts = Vec::new();
    for Match { at: (start, end), .. } in matches(&pattern, &subject, true)? {
        if end > start || (start > 0 && start < subject.len()) {
            parts.push(Text::copied(&subject[from..start]));
            from = end;
        }
    }
    parts.push(Text::copied(&subject[from..]));

    Some(List::new(parts))
}

/// Adds the replacement of the match, whose `$1`, `${1}` and `\1` are its groups.
fn replace(out: &mut Vec<u8>, mut replacement: &[u8], found: &Match) {
    while let Some((&first, rest)) = replacement.split_first() {
        let braced = first == b'$' && rest.first() == Some(&b'{');
        let digits = &rest[usize::from(braced)..];
        let count = digits.iter().take(2).take_while(|digit| digit.is_ascii_digit()).count();
        if !matches!(first, b'$' | b'\\') || count == 0 || (braced && digits.get(count) != Some(&b'}')) {
            out.push(first);
            replacement = rest;
            continue;
        }
        let group = digits[..count].iter().fold(0, |group, digit| group * 10 + usize::from(digit - b'0'));
        if let Some((_, Some(text))) = found.groups.get(group) {
            out.extend_from_slice(text);
        }
        replacement = &digits[count + usize::from(braced)..];
    }
}

fn replaced(pattern: &[u8], replacement: &[u8], subject: &[u8], limit: i64) -> Option<Text> {
    let found = matches(pattern, subject, true)?;
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    let (mut out, mut from) = (Vec::with_capacity(subject.len()), 0);
    REPLACED.set(found.len().min(most) as i64);
    for each in found.iter().take(most) {
        out.extend_from_slice(&subject[from..each.at.0]);
        replace(&mut out, replacement, each);
        from = each.at.1;
    }
    out.extend_from_slice(&subject[from..]);

    Some(Text::new(out))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_replace_texts(pattern: Taken, replacement: Taken, subject: Taken) -> Option<Text> {
    replaced(&pattern, &replacement, &subject, -1)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_replace_counted(
    pattern: Taken,
    replacement: Taken,
    subject: Taken,
    limit: i64,
) -> Option<Text> {
    replaced(&pattern, &replacement, &subject, limit)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_replaced() -> i64 {
    REPLACED.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_last_error_msg_texts() -> Text {
    Text::copied(b"Internal error")
}

/// The text with a `\` before each character that a pattern reads as more than itself.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_quote_texts(text: Taken, delimiter: Taken) -> Text {
    let mut out = Vec::with_capacity(text.len());
    for &byte in text.iter() {
        if b".\\+*?[^]$(){}=!<>|:-#/".contains(&byte) && (byte != b'/' || delimiter.contains(&byte)) {
            out.push(b'\\');
        }
        out.push(byte);
    }

    Text::new(out)
}
