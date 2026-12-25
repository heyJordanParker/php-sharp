//! The answer of each group of methods that call each other, kept by all that decides it.
//!
//! A solve takes the groups callees first, so a group's key holds what each method it calls outside itself came out
//! as. A save solves the groups its edit changed, and reaches their callers only where an answer came out different:
//! every other group's key is the one the last solve kept its answer under.

use std::collections::BTreeMap;
use std::sync::Arc;

use mago_codex::metadata::CodebaseMetadata;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::Span;
use mago_word::Word;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;
use serde::de::Error;

use super::Call;
use super::Changed;
use super::EffectSummary;
use super::Item;
use super::Origin;
use super::TypeArgument;
use super::built_by_sharp;

/// What names a summary's content: the hash of the file's summaries that hold it, and its place among them.
pub type SummaryName = ([u8; 32], u32);

/// The answer of each group the last solve made, by the group's key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SolvedGroups(BTreeMap<[u8; 32], Arc<[Answer]>>);

/// What one body of a group does, with what a caller's key holds of it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Answer {
    full: Vec<Kept>,
    /// What it does as a body that builds `this`, when that differs.
    quiet: Option<Vec<Kept>>,
    full_hash: [u8; 32],
    quiet_hash: [u8; 32],
}

/// An item with where it comes from, a callee named by the call of the body and which of its targets it is, since a
/// body's place among all the bodies moves from one solve to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    item: Item,
    span: Span,
    cause: (Word, Word),
    via: Option<(u32, u32, Item)>,
}

/// [`SolvedGroups`] as it is stored: the same items and names stand in thousands of answers, so each is written once
/// and an answer holds its place.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Stored {
    items: Vec<Item>,
    causes: Vec<(Word, Word)>,
    groups: Vec<([u8; 32], Vec<StoredAnswer>)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredAnswer {
    full: Vec<StoredKept>,
    quiet: Option<Vec<StoredKept>>,
    full_hash: [u8; 32],
    quiet_hash: Option<[u8; 32]>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredKept {
    item: u32,
    span: Span,
    cause: u32,
    via: Option<(u32, u32, u32)>,
}

/// The values written so far, each once.
struct Table<T> {
    values: Vec<T>,
    places: HashMap<T, u32>,
}

impl<T> Table<T>
where
    T: Copy + Eq + std::hash::Hash,
{
    fn new() -> Self {
        Self { values: Vec::new(), places: HashMap::default() }
    }

    fn place(&mut self, value: T) -> u32 {
        *self.places.entry(value).or_insert_with(|| {
            self.values.push(value);
            u32::try_from(self.values.len() - 1).unwrap_or(u32::MAX)
        })
    }
}

impl Serialize for SolvedGroups {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut items = Table::new();
        let mut causes = Table::new();
        let mut write = |kept: &[Kept]| -> Vec<StoredKept> {
            kept.iter()
                .map(|kept| StoredKept {
                    item: items.place(kept.item),
                    span: kept.span,
                    cause: causes.place(kept.cause),
                    via: kept.via.map(|(call, target, item)| (call, target, items.place(item))),
                })
                .collect()
        };
        let groups = self
            .0
            .iter()
            .map(|(key, answers)| {
                let answers = answers
                    .iter()
                    .map(|answer| StoredAnswer {
                        full: write(&answer.full),
                        quiet: answer.quiet.as_deref().map(&mut write),
                        full_hash: answer.full_hash,
                        quiet_hash: (answer.quiet_hash != answer.full_hash).then_some(answer.quiet_hash),
                    })
                    .collect();

                (*key, answers)
            })
            .collect();

        Stored { items: items.values, causes: causes.values, groups }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SolvedGroups {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let stored = Stored::deserialize(deserializer)?;
        let item = |place: u32| stored.items.get(place as usize).copied().ok_or_else(|| Error::custom("no such item"));
        let read = |kept: Vec<StoredKept>| -> Result<Vec<Kept>, D::Error> {
            kept.into_iter()
                .map(|kept| {
                    Ok(Kept {
                        item: item(kept.item)?,
                        span: kept.span,
                        cause: *stored.causes.get(kept.cause as usize).ok_or_else(|| Error::custom("no such cause"))?,
                        via: match kept.via {
                            Some((call, target, place)) => Some((call, target, item(place)?)),
                            None => None,
                        },
                    })
                })
                .collect()
        };
        let mut groups = BTreeMap::new();
        for (key, answers) in stored.groups {
            let answers = answers
                .into_iter()
                .map(|answer| {
                    Ok(Answer {
                        full: read(answer.full)?,
                        quiet: answer.quiet.map(&read).transpose()?,
                        full_hash: answer.full_hash,
                        quiet_hash: answer.quiet_hash.unwrap_or(answer.full_hash),
                    })
                })
                .collect::<Result<_, D::Error>>()?;
            groups.insert(key, answers);
        }

        Ok(Self(groups))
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
    pub calls: &'solve [Vec<Call>],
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
    pub(super) fn key(&self, part: &[usize], solved: &Solved) -> [u8; 32] {
        let within: HashMap<usize, u32> =
            part.iter().enumerate().map(|(at, &body)| (body, u32::try_from(at).unwrap_or(u32::MAX))).collect();
        let mut hasher = blake3::Hasher::new();
        encoded(&part.len(), &mut hasher);
        for &body in part {
            let (summaries, at) = self.names[body];
            hasher.update(&summaries);
            encoded(&at, &mut hasher);
            hasher.update(&[u8::from(self.built_in_sharp[body]), u8::from(self.accessors[body])]);
            let mut shared: Vec<Vec<u8>> = self.shared_results[body]
                .iter()
                .filter_map(|root| bincode::serde::encode_to_vec(root, bincode::config::standard()).ok())
                .collect();
            shared.sort_unstable();
            encoded(&shared, &mut hasher);
            for (call, targets) in self.calls[body].iter().zip(&self.targets[body]) {
                encoded(&targets.len(), &mut hasher);
                for target in targets {
                    if let Some(at) = within.get(target) {
                        hasher.update(&[1]);
                        encoded(&at, &mut hasher);
                    } else {
                        hasher.update(&[0, u8::from(self.built_in_sharp[*target]), u8::from(self.accessors[*target])]);
                        hasher.update(&solved.full_hashes[*target]);
                        hasher.update(&solved.quiet_hashes[*target]);
                    }
                }
                for argument in &call.type_arguments {
                    if let TypeArgument::Type { class: Some(class), .. } = argument {
                        hasher.update(&[u8::from(built_by_sharp(self.codebase, *class))]);
                    }
                }
            }
        }

        hasher.finalize().into()
    }

    /// `solved`, the items of `body`, as a later solve takes them.
    fn keep(&self, body: usize, solved: &[(Item, Origin)]) -> Vec<Kept> {
        solved
            .iter()
            .map(|(item, origin)| {
                let via = origin.via.and_then(|(source, callee_item)| {
                    self.calls[body].iter().zip(&self.targets[body]).enumerate().find_map(|(call, (made, targets))| {
                        let target = targets.iter().position(|&target| target == source)?;

                        (made.span == origin.span)
                            .then(|| u32::try_from(call).ok().zip(u32::try_from(target).ok()))
                            .flatten()
                            .map(|(call, target)| (call, target, callee_item))
                    })
                });

                Kept { item: *item, span: origin.span, cause: origin.cause, via }
            })
            .collect()
    }

    fn taken(&self, body: usize, kept: &[Kept]) -> Vec<(Item, Origin)> {
        kept.iter()
            .map(|kept| {
                let via = kept.via.and_then(|(call, target, callee_item)| {
                    let source = *self.targets[body].get(call as usize)?.get(target as usize)?;

                    Some((source, callee_item))
                });

                (kept.item, Origin { span: kept.span, cause: kept.cause, via })
            })
            .collect()
    }

    /// Takes the answer `previous` kept under `key` for the group `part`, into `solved`, and gives whether it held one.
    pub(super) fn take(
        &self,
        previous: &SolvedGroups,
        next: &mut SolvedGroups,
        key: [u8; 32],
        part: &[usize],
        solved: &mut Solved,
    ) -> bool {
        let Some(answers) = previous.0.get(&key).filter(|answers| answers.len() == part.len()) else {
            return false;
        };
        for (&body, answer) in part.iter().zip(answers.iter()) {
            solved.full[body] = self.taken(body, &answer.full);
            solved.quiet[body] = self.taken(body, answer.quiet.as_deref().unwrap_or(&answer.full));
            solved.full_hashes[body] = answer.full_hash;
            solved.quiet_hashes[body] = answer.quiet_hash;
        }
        next.0.insert(key, Arc::clone(answers));

        true
    }

    /// Keeps in `next` the answer of the group `part`, which `solved` holds, under `key`.
    pub(super) fn keep_group(&self, next: &mut SolvedGroups, key: [u8; 32], part: &[usize], solved: &mut Solved) {
        let answers = part
            .iter()
            .map(|&body| {
                let full = self.keep(body, &solved.full[body]);
                let quiet = Some(self.keep(body, &solved.quiet[body])).filter(|quiet| *quiet != full);
                let full_hash = answer_hash(&solved.full[body]);
                let quiet_hash = answer_hash(&solved.quiet[body]);
                solved.full_hashes[body] = full_hash;
                solved.quiet_hashes[body] = quiet_hash;

                Answer { full, quiet, full_hash, quiet_hash }
            })
            .collect();
        next.0.insert(key, answers);
    }
}
