//! The answer of each group of methods that call each other, kept by all that decides it.
//!
//! A solve takes the groups callees first, so a group's key holds what each method it calls outside itself came out
//! as. A save solves the groups its edit changed, and reaches their callers only where an answer came out different:
//! every other group's key is the one the last solve kept its answer under.

use std::collections::BTreeMap;

use mago_codex::metadata::CodebaseMetadata;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::Span;
use mago_word::Word;
use serde::Serialize;

use super::Changed;
use super::EffectSummary;
use super::Item;
use super::Origin;
use super::TypeArgument;
use super::built_by_sharp;

/// What names a summary's content: the hash of the file's summaries that hold it, and its place among them.
pub type SummaryName = ([u8; 32], u32);

/// The answers a solve takes from, by each group's key.
pub(super) type Previous = BTreeMap<[u8; 32], Vec<Answer>>;

/// The answer of each group the last solve made, by the group's key. The same items and names stand in thousands of
/// answers, so each is held once and an answer holds its place.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct SolvedGroups {
    items: Table<Item>,
    causes: Table<(Word, Word)>,
    groups: Previous,
}

impl SolvedGroups {
    /// Where a solve keeps its answers, and the answers it takes from: an answer moves from one to the other.
    pub(super) fn into_solve(self) -> (Self, Previous) {
        (Self { items: self.items, causes: self.causes, groups: BTreeMap::new() }, self.groups)
    }
}

/// What one body of a group does, with what a caller's key holds of it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Answer {
    full: Vec<Kept>,
    /// What it does as a body that builds `this`, when that differs.
    quiet: Option<Vec<Kept>>,
    full_hash: [u8; 32],
    quiet_hash: Option<[u8; 32]>,
}

/// An item with where it comes from, a callee named by the call of the body and which of its targets it is, since a
/// body's place among all the bodies moves from one solve to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Kept {
    item: u32,
    span: Span,
    cause: u32,
    via: Option<(u32, u32, u32)>,
}

/// The values written so far, each once.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(deserialize = "T: Eq + std::hash::Hash + serde::Deserialize<'de>", serialize = "T: serde::Serialize"))]
struct Table<T>
where
    T: Eq + std::hash::Hash,
{
    values: Vec<T>,
    /// Where each value stands, filled when the first one is written.
    #[serde(skip)]
    places: HashMap<T, u32>,
}

impl<T> Default for Table<T>
where
    T: Eq + std::hash::Hash,
{
    fn default() -> Self {
        Self { values: Vec::new(), places: HashMap::default() }
    }
}

impl<T> Table<T>
where
    T: Copy + Eq + std::hash::Hash,
{
    fn place(&mut self, value: T) -> u32 {
        if self.places.len() < self.values.len() {
            self.places = self.values.iter().copied().zip(0..).collect();
        }

        *self.places.entry(value).or_insert_with(|| {
            self.values.push(value);
            u32::try_from(self.values.len() - 1).unwrap_or(u32::MAX)
        })
    }

    fn get(&self, place: u32) -> Option<T> {
        self.values.get(place as usize).copied()
    }
}

/// The items of each body as a solve finds them, with the hashes a caller's key holds.
pub(super) struct Solved {
    pub full: Vec<Vec<(Item, Origin)>>,
    /// The items of each body as one that builds `this`.
    pub quiet: Vec<Vec<(Item, Origin)>>,
    pub full_hashes: Vec<[u8; 32]>,
    pub quiet_hashes: Vec<[u8; 32]>,
}

/// The bodies of one solve, as a group's key and answer read them.
pub(super) struct Solve<'solve> {
    pub codebase: &'solve CodebaseMetadata,
    pub names: &'solve [SummaryName],
    pub summaries: &'solve [&'solve EffectSummary],
    pub targets: &'solve [Vec<Vec<usize>>],
    pub shared_results: &'solve [HashSet<Changed>],
    pub built_in_sharp: &'solve [bool],
    pub accessors: &'solve [bool],
}

fn encoded(value: &impl Serialize, into: &mut blake3::Hasher) {
    // Encoding into memory fails only for a value `serde` itself refuses, which no item or body is.
    if let Ok(bytes) = bincode::serde::encode_to_vec(value, bincode::config::standard()) {
        into.update(&bytes);
    }
}

/// `count` as a group's key holds it.
#[allow(clippy::little_endian_bytes)]
fn number(count: usize) -> [u8; 8] {
    (count as u64).to_le_bytes()
}

/// The name of a summary no file's summaries hold, by its own bytes.
pub(super) fn named(summary: &EffectSummary) -> SummaryName {
    let mut hasher = blake3::Hasher::new();
    encoded(summary, &mut hasher);

    (hasher.finalize().into(), 0)
}

/// The hash of the items of `solved`, in their order, which is all a caller reads of a callee.
fn answer_hash(solved: &[(Item, Origin)]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    let items: Vec<Item> = solved.iter().map(|(item, _)| *item).collect();
    encoded(&items, &mut hasher);

    hasher.finalize().into()
}

impl Solve<'_> {
    /// The key of the group `part`, whose callees outside it came out as `solved` hashes them.
    #[allow(clippy::little_endian_bytes)]
    pub(super) fn key(&self, part: &[usize], solved: &Solved) -> [u8; 32] {
        let within: HashMap<usize, u32> =
            part.iter().enumerate().map(|(at, &body)| (body, u32::try_from(at).unwrap_or(u32::MAX))).collect();
        // What the key holds is gathered first, since the hash of many short pieces costs more than they do.
        let mut held: Vec<u8> = Vec::with_capacity(256);
        held.extend(number(part.len()));
        for &body in part {
            let (summaries, at) = self.names[body];
            held.extend_from_slice(&summaries);
            held.extend(at.to_le_bytes());
            held.extend_from_slice(&[u8::from(self.built_in_sharp[body]), u8::from(self.accessors[body])]);
            let mut shared: Vec<Vec<u8>> = self.shared_results[body]
                .iter()
                .filter_map(|root| bincode::serde::encode_to_vec(root, bincode::config::standard()).ok())
                .collect();
            shared.sort_unstable();
            held.extend(number(shared.len()));
            for root in shared {
                held.extend(number(root.len()));
                held.extend(root);
            }
            for (call, targets) in self.summaries[body].calls.iter().zip(&self.targets[body]) {
                held.extend(number(targets.len()));
                for target in targets {
                    if let Some(at) = within.get(target) {
                        held.extend_from_slice(&[1]);
                        held.extend(at.to_le_bytes());
                    } else {
                        held.extend_from_slice(&[
                            0,
                            u8::from(self.built_in_sharp[*target]),
                            u8::from(self.accessors[*target]),
                        ]);
                        held.extend_from_slice(&solved.full_hashes[*target]);
                        held.extend_from_slice(&solved.quiet_hashes[*target]);
                    }
                }
                for argument in &call.type_arguments {
                    if let TypeArgument::Type { class: Some(class), .. } = argument {
                        held.extend_from_slice(&[u8::from(built_by_sharp(self.codebase, *class))]);
                    }
                }
            }
        }

        *blake3::hash(&held).as_bytes()
    }

    /// `solved`, the items of `body`, as a later solve takes them.
    fn keep(&self, next: &mut SolvedGroups, body: usize, solved: &[(Item, Origin)]) -> Vec<Kept> {
        solved
            .iter()
            .map(|(item, origin)| {
                let via = origin.via.and_then(|(source, callee_item)| {
                    self.summaries[body].calls.iter().zip(&self.targets[body]).enumerate().find_map(
                        |(call, (made, targets))| {
                            let target = targets.iter().position(|&target| target == source)?;

                            (made.span == origin.span)
                                .then(|| u32::try_from(call).ok().zip(u32::try_from(target).ok()))
                                .flatten()
                                .map(|(call, target)| (call, target, next.items.place(callee_item)))
                        },
                    )
                });

                Kept { item: next.items.place(*item), span: origin.span, cause: next.causes.place(origin.cause), via }
            })
            .collect()
    }

    /// The items `kept` of `body`, or `None` when the tables don't hold what it names.
    fn taken(&self, tables: &SolvedGroups, body: usize, kept: &[Kept]) -> Option<Vec<(Item, Origin)>> {
        kept.iter()
            .map(|kept| {
                let via = kept.via.and_then(|(call, target, callee_item)| {
                    let source = *self.targets[body].get(call as usize)?.get(target as usize)?;

                    Some((source, tables.items.get(callee_item)?))
                });
                let origin = Origin { span: kept.span, cause: tables.causes.get(kept.cause)?, via };

                Some((tables.items.get(kept.item)?, origin))
            })
            .collect()
    }

    /// Moves the answer `previous` holds under `key` for the group `part` into `next` and its items into `solved`, and
    /// gives whether it held one.
    pub(super) fn take(
        &self,
        previous: &mut Previous,
        next: &mut SolvedGroups,
        key: [u8; 32],
        part: &[usize],
        solved: &mut Solved,
    ) -> bool {
        let Some(answers) = previous.remove(&key).filter(|answers| answers.len() == part.len()) else {
            return false;
        };
        for (&body, answer) in part.iter().zip(&answers) {
            let quiet = answer.quiet.as_deref().unwrap_or(&answer.full);
            let Some((full, quiet)) = self.taken(next, body, &answer.full).zip(self.taken(next, body, quiet)) else {
                return false;
            };
            solved.full[body] = full;
            solved.quiet[body] = quiet;
            solved.full_hashes[body] = answer.full_hash;
            solved.quiet_hashes[body] = answer.quiet_hash.unwrap_or(answer.full_hash);
        }
        next.groups.insert(key, answers);

        true
    }

    /// Keeps in `next` the answer of the group `part`, which `solved` holds, under `key`.
    pub(super) fn keep_group(&self, next: &mut SolvedGroups, key: [u8; 32], part: &[usize], solved: &mut Solved) {
        let answers = part
            .iter()
            .map(|&body| {
                let full = self.keep(next, body, &solved.full[body]);
                let quiet = Some(self.keep(next, body, &solved.quiet[body])).filter(|quiet| *quiet != full);
                let full_hash = answer_hash(&solved.full[body]);
                let quiet_hash = answer_hash(&solved.quiet[body]);
                solved.full_hashes[body] = full_hash;
                solved.quiet_hashes[body] = quiet_hash;

                Answer { full, quiet, full_hash, quiet_hash: Some(quiet_hash).filter(|hash| *hash != full_hash) }
            })
            .collect();
        next.groups.insert(key, answers);
    }
}
