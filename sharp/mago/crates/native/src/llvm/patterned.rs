//! Asks whether a text matches a pattern the program writes out by a table worked out here.
//!
//! `preg_match("/\\A[0-9]+\\z/", text)` has PCRE compile its pattern as the program runs, and a program that calls it
//! links all of PCRE. A pattern of characters, classes, groups, `|` and repeats, which nothing asks the parts of, says
//! no more than which texts it takes. So the compiler works out a table of steps from it, and the program reads its
//! text through that, one byte after another.

use mago_hash::HashMap;

use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Program;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_patterned(mut program: Program) -> Program {
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut Patterned);
    }

    program
}

struct Patterned;

impl Change for Patterned {
    fn replaces(&mut self, value: &mut Expression) -> bool {
        if let Expression::Runtime("sharp_preg_match", _, given) = value
            && let [pattern, text] = given.as_slice()
            && let Expression::Text(pattern) = without_site(pattern)
            && let Some(table) = table(pattern)
        {
            let (symbol, table) = match short(&table) {
                Some(short) => ("sharp_text_matches_short", short),
                None => ("sharp_text_matches", table),
            };
            *value = Expression::Runtime(symbol, Type::Int, vec![Expression::Text(table), text.clone()]);
        }

        false
    }
}

/// The most places a pattern may have before its table is worked out, and the most states after.
const PLACES: usize = 400;
const STATES: usize = 200;
/// The most times a part may be repeated by a number.
const TIMES: usize = 64;

/// Which bytes a place takes.
type Bytes = [bool; 256];

enum Tree {
    Bytes(Box<Bytes>),
    /// Where the text starts, and where it has ended.
    Start,
    End,
    Row(Vec<Self>),
    Either(Vec<Self>),
    /// From so many times to so many, or any number of them.
    Repeat(Box<Self>, usize, Option<usize>),
}

/// The table `sharp_text_matches` reads, or none for a pattern this reads no part of.
///
/// It holds how many kinds of bytes there are, the kind of each of the 256, and then for each state whether a text may
/// end there, and the next state for each kind. The first state is the start.
fn table(pattern: &[u8]) -> Option<Vec<u8>> {
    let (pattern, folds) = match pattern.strip_suffix(b"i") {
        Some(pattern) => (pattern, true),
        None => (pattern, false),
    };
    // Any other sign may stand around a pattern too, and a bracket closes with its other half.
    let (around, pattern) = pattern.split_first()?;
    if !b"/~#%@!".contains(around) {
        return None;
    }
    let pattern = pattern.strip_suffix(&[*around])?;
    let mut reader = Reader { pattern, at: 0, folds };
    let tree = reader.either()?;
    if reader.at != pattern.len() {
        return None;
    }
    let mut places = Places { list: vec![Place::Found] };
    let start = places.of(&tree, 0)?;

    places.table(start)
}

/// The table `sharp_text_matches_short` reads, for one of [`table`] with few enough states that a number holds what
/// follows each of them. A step is then one shift of that number, which waits for no state to be looked up.
///
/// It holds the kind of each of the 256 bytes, a number with a bit where each state a text may end in stands, and then
/// for each kind the number with the next state of each state. A state is told by where in a number it stands.
fn short(table: &[u8]) -> Option<Vec<u8>> {
    let (count, table) = table.split_first()?;
    let (kinds, states) = table.split_at_checked(256)?;
    let count = usize::from(*count);
    let states: Vec<&[u8]> = states.chunks(count + 1).collect();
    if states.len() > SHORT {
        return None;
    }
    let row = |of: usize, scale: u64| {
        let numbers = states.iter().zip(0..).map(|(state, at)| (scale * u64::from(state[of])) << (WIDTH * at));

        numbers.fold(0u64, |row, number| row | number)
    };
    let rows = std::iter::once(row(0, 1)).chain((1..=count).map(|kind| row(kind, u64::from(WIDTH))));
    let mut short = kinds.to_vec();
    short.extend(rows.flat_map(u64::to_le_bytes));

    Some(short)
}

/// How many bits of a number say where in one a state stands, and how many states a number has room for.
const WIDTH: u32 = 6;
const SHORT: usize = 10;

struct Reader<'pattern> {
    pattern: &'pattern [u8],
    at: usize,
    /// Whether a letter also means the same one in the other case.
    folds: bool,
}

impl Reader<'_> {
    fn takes(&mut self, text: &[u8]) -> bool {
        let found = self.pattern[self.at..].starts_with(text);
        if found {
            self.at += text.len();
        }

        found
    }

    fn next(&mut self) -> Option<u8> {
        let byte = *self.pattern.get(self.at)?;
        self.at += 1;

        Some(byte)
    }

    fn either(&mut self) -> Option<Tree> {
        let mut found = vec![self.row()?];
        while self.takes(b"|") {
            found.push(self.row()?);
        }

        Some(Tree::Either(found))
    }

    fn row(&mut self) -> Option<Tree> {
        let mut found = Vec::new();
        while self.pattern.get(self.at).is_some_and(|byte| !b"|)".contains(byte)) {
            let part = self.part()?;
            found.push(self.repeated(part)?);
        }

        Some(Tree::Row(found))
    }

    fn part(&mut self) -> Option<Tree> {
        Some(match self.next()? {
            b'^' => Tree::Start,
            // It also holds before a last `\n`, which only a place with nothing after it can tell so.
            b'$' if self.at == self.pattern.len() => {
                Tree::Either(vec![Tree::End, Tree::Row(vec![only(b'\n'), Tree::End])])
            }
            b'.' => {
                let mut bytes = Box::new([true; 256]);
                bytes[usize::from(b'\n')] = false;

                Tree::Bytes(bytes)
            }
            b'(' => {
                if !self.takes(b"?:") && matches!(self.pattern.get(self.at), Some(b'?' | b'*')) {
                    return None;
                }
                let inner = self.either()?;
                if !self.takes(b")") {
                    return None;
                }

                inner
            }
            b'[' => self.class()?,
            b'\\' if self.takes(b"A") => Tree::Start,
            b'\\' if self.takes(b"z") => Tree::End,
            b'\\' => {
                let mut bytes = Box::new([false; 256]);
                self.escaped(&mut bytes)?;

                Tree::Bytes(bytes)
            }
            b'$' | b'*' | b'+' | b'?' | b'{' => return None,
            byte => {
                let mut bytes = Box::new([false; 256]);
                bytes[usize::from(byte)] = true;
                self.fold(&mut bytes);

                Tree::Bytes(bytes)
            }
        })
    }

    /// The part as often as what follows it says.
    fn repeated(&mut self, part: Tree) -> Option<Tree> {
        let (least, most) = match self.pattern.get(self.at) {
            Some(b'*') => (0, None),
            Some(b'+') => (1, None),
            Some(b'?') => (0, Some(1)),
            Some(b'{') => {
                self.at += 1;
                let least = self.number()?;
                let most = if self.takes(b",") {
                    if self.pattern.get(self.at) == Some(&b'}') { None } else { Some(self.number()?) }
                } else {
                    Some(least)
                };
                if self.pattern.get(self.at) != Some(&b'}') || most.is_some_and(|most| most < least) {
                    return None;
                }

                (least, most)
            }
            _ => return Some(part),
        };
        self.at += 1;
        // Whether it takes few or many at first says nothing about which texts it takes, but one that gives none back
        // does.
        self.takes(b"?");
        if matches!(self.pattern.get(self.at), Some(b'+' | b'*' | b'?' | b'{')) {
            return None;
        }

        Some(Tree::Repeat(Box::new(part), least, most))
    }

    fn number(&mut self) -> Option<usize> {
        let from = self.at;
        while self.pattern.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        let number = std::str::from_utf8(&self.pattern[from..self.at]).ok()?.parse().ok()?;

        (number <= TIMES).then_some(number)
    }

    /// The rest of a `[`.
    fn class(&mut self) -> Option<Tree> {
        let without = self.takes(b"^");
        let mut bytes = Box::new([false; 256]);
        let from = self.at;
        loop {
            let first = match self.next()? {
                b']' if self.at > from + 1 => break,
                b']' => return None,
                b'[' if matches!(self.pattern.get(self.at), Some(b':' | b'.' | b'=')) => return None,
                b'\\' => self.escaped(&mut bytes)?,
                byte => Some(byte),
            };
            let Some(first) = first else {
                // What stands after a class of its own, as in `\d-x`, is no range.
                if self.pattern.get(self.at) == Some(&b'-') && self.pattern.get(self.at + 1) != Some(&b']') {
                    return None;
                }
                continue;
            };
            let mut last = first;
            if self.pattern.get(self.at) == Some(&b'-') && self.pattern.get(self.at + 1) != Some(&b']') {
                self.at += 1;
                last = match self.next()? {
                    b'\\' => self.escaped(&mut bytes)??,
                    b'[' => return None,
                    byte => byte,
                };
            }
            if last < first {
                return None;
            }
            bytes[usize::from(first)..=usize::from(last)].fill(true);
        }
        self.fold(&mut bytes);
        if without {
            for byte in bytes.iter_mut() {
                *byte = !*byte;
            }
        }

        Some(Tree::Bytes(bytes))
    }

    fn fold(&self, bytes: &mut Bytes) {
        for byte in (b'a'..=b'z').filter(|_| self.folds) {
            let (small, large) = (usize::from(byte), usize::from(byte.to_ascii_uppercase()));
            let either = bytes[small] || bytes[large];
            (bytes[small], bytes[large]) = (either, either);
        }
    }

    /// The one byte that what stands after a `\` means, or none where it means several. The bytes get each of them.
    fn escaped(&mut self, bytes: &mut Bytes) -> Option<Option<u8>> {
        let byte = match self.next()? {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'f' => 0x0c,
            kind @ (b'd' | b'D' | b'w' | b'W' | b's' | b'S') => {
                for (byte, held) in (0..=u8::MAX).zip(bytes) {
                    let of = match kind.to_ascii_lowercase() {
                        b'd' => byte.is_ascii_digit(),
                        b'w' => byte.is_ascii_alphanumeric() || byte == b'_',
                        _ => matches!(byte, b' ' | 9..=13),
                    };
                    *held |= of == kind.is_ascii_lowercase();
                }

                return Some(None);
            }
            byte if byte.is_ascii_alphanumeric() || !byte.is_ascii() => return None,
            byte => byte,
        };
        bytes[usize::from(byte)] = true;

        Some(Some(byte))
    }
}

fn only(byte: u8) -> Tree {
    let mut bytes = Box::new([false; 256]);
    bytes[usize::from(byte)] = true;

    Tree::Bytes(bytes)
}

/// A place in the pattern, with the one after it.
enum Place {
    Found,
    Byte(Box<Bytes>, usize),
    Start(usize),
    End(usize),
    Any(Vec<usize>),
}

struct Places {
    list: Vec<Place>,
}

impl Places {
    fn add(&mut self, place: Place) -> Option<usize> {
        self.list.push(place);

        (self.list.len() <= PLACES).then(|| self.list.len() - 1)
    }

    /// The place the tree starts at, where what follows it starts at `next`.
    fn of(&mut self, tree: &Tree, next: usize) -> Option<usize> {
        match tree {
            Tree::Bytes(bytes) => self.add(Place::Byte(bytes.clone(), next)),
            Tree::Start => self.add(Place::Start(next)),
            Tree::End => self.add(Place::End(next)),
            Tree::Row(parts) => parts.iter().rev().try_fold(next, |next, part| self.of(part, next)),
            Tree::Either(parts) => {
                let parts = parts.iter().map(|part| self.of(part, next)).collect::<Option<Vec<_>>>()?;

                self.add(Place::Any(parts))
            }
            Tree::Repeat(part, least, most) => {
                let mut at = next;
                match most {
                    Some(most) => {
                        for _ in *least..*most {
                            let once = self.of(part, at)?;
                            at = self.add(Place::Any(vec![once, next]))?;
                        }
                    }
                    None => {
                        at = self.add(Place::Any(Vec::new()))?;
                        let once = self.of(part, at)?;
                        self.list[at] = Place::Any(vec![once, next]);
                    }
                }
                for _ in 0..*least {
                    at = self.of(part, at)?;
                }

                Some(at)
            }
        }
    }

    /// The places that take a byte, or ask whether the text has ended, which the places reach past no byte. One that
    /// has the whole pattern behind it takes any text, and stands alone.
    fn reached(&self, from: impl IntoIterator<Item = usize>, first: bool, ended: bool) -> Vec<usize> {
        let mut waiting: Vec<usize> = from.into_iter().collect();
        let mut seen = vec![false; self.list.len()];
        let mut found = Vec::new();
        while let Some(at) = waiting.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            match &self.list[at] {
                Place::Found => return vec![at],
                Place::Byte(..) => found.push(at),
                Place::Start(next) if first => waiting.push(*next),
                Place::Start(_) => {}
                Place::End(next) if ended => waiting.push(*next),
                Place::End(_) => found.push(at),
                Place::Any(parts) => waiting.extend(parts),
            }
        }
        found.sort_unstable();

        found
    }

    fn table(&self, start: usize) -> Option<Vec<u8>> {
        let mut kinds: HashMap<Vec<bool>, u8> = HashMap::default();
        let mut table = vec![0];
        let mut samples = Vec::new();
        for byte in 0..256 {
            let taken = self.list.iter().filter_map(|place| match place {
                Place::Byte(bytes, _) => Some(bytes[byte]),
                _ => None,
            });
            let next = u8::try_from(kinds.len()).ok()?;
            table.push(*kinds.entry(taken.collect()).or_insert_with(|| {
                samples.push(byte);
                next
            }));
        }
        table[0] = u8::try_from(samples.len()).ok()?;
        let mut states = vec![self.reached([start], true, false)];
        let mut at = 0;
        while let Some(state) = states.get(at).cloned() {
            let ended = self.reached(state.iter().copied(), at == 0, true);
            table.push(u8::from(ended == [0]));
            for &byte in &samples {
                let past = state.iter().filter_map(|&place| match &self.list[place] {
                    Place::Byte(bytes, next) if bytes[byte] => Some(*next),
                    _ => None,
                });
                // A text matches wherever in it the pattern starts.
                let next = if state == [0] { state.clone() } else { self.reached(past.chain([start]), false, false) };
                let place = states.iter().position(|held| *held == next).unwrap_or_else(|| {
                    states.push(next);
                    states.len() - 1
                });
                table.push(u8::try_from(place).ok()?);
            }
            at += 1;
            if states.len() > STATES {
                return None;
            }
        }

        Some(table)
    }
}
