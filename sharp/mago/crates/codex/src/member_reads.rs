//! The members one file's analysis reads the signature of.
//!
//! Each is recorded where the codebase hands the member out, so no check has to record what it read: a save asks the
//! code that read a member when that member's signature changes.

use std::cell::RefCell;

use mago_hash::HashSet;
use mago_word::Word;

use crate::metadata::function_like::FunctionLikeMetadata;
use crate::reference::ReferenceOrigin;
use crate::symbol::SymbolIdentifier;

thread_local! {
    static READS: RefCell<Reads> = RefCell::default();
}

#[derive(Default)]
struct Reads {
    reader: Option<SymbolIdentifier>,
    made: HashSet<(SymbolIdentifier, SymbolIdentifier)>,
    /// `made` in the order each was first read, which is the same each time one file is analyzed.
    in_order: Vec<(SymbolIdentifier, SymbolIdentifier)>,
}

/// The reader that reads until this is dropped, when the one before reads again.
pub struct Reader(Option<SymbolIdentifier>);

/// Attributes each member read on this thread to the symbol `origin` names, until the value this returns is dropped. A
/// file's own code records no read.
#[must_use]
pub fn read_as(origin: ReferenceOrigin) -> Reader {
    let reader = match origin {
        ReferenceOrigin::Symbol(symbol) => Some(symbol),
        ReferenceOrigin::File(_) => None,
    };

    Reader(READS.with_borrow_mut(|reads| std::mem::replace(&mut reads.reader, reader)))
}

impl Drop for Reader {
    fn drop(&mut self) {
        READS.with_borrow_mut(|reads| reads.reader = self.0);
    }
}

/// Each reader and the member it read, since this thread last gave them, each once.
#[must_use]
pub fn take() -> Vec<(SymbolIdentifier, SymbolIdentifier)> {
    READS.with_borrow_mut(|reads| {
        reads.made.clear();
        std::mem::take(&mut reads.in_order)
    })
}

/// Records that the reader read the member `member`, a method by its class and name.
pub(crate) fn record(member: SymbolIdentifier) {
    if member.0.is_empty() {
        return;
    }

    READS.with_borrow_mut(|reads| {
        // A class that reads its own member is in the file that declares it, which a change to the member analyzes.
        if let Some(reader) = reads.reader
            && reader.0 != member.0
        {
            if reads.made.insert((reader, member)) {
                reads.in_order.push((reader, member));
            }
        }
    });
}

/// The members each reader read, as one analysis recorded them.
///
/// Each reader holds its members alone, with no index back from a member: a save asks who read a member once, in one
/// walk of them, where an index would be kept in step for every read of every file analyzed again. The members keep the
/// order they were first read in, not their own: comparing two compares their names, which costs more than the read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct MemberReads(crate::lists::Lists<SymbolIdentifier>);

impl MemberReads {
    /// Records that `reader` read each of `members`, none of them twice.
    pub(crate) fn add(&mut self, reader: SymbolIdentifier, members: Vec<SymbolIdentifier>) {
        match self.0.get(&reader) {
            None => self.0.insert(reader, members),
            Some(held) if *held == members => {}
            Some(held) => {
                let have: HashSet<SymbolIdentifier> = held.iter().copied().collect();
                self.0.of(reader).extend(members.into_iter().filter(|member| !have.contains(member)));
            }
        }
    }

    /// Takes each reader's reads from `other`.
    pub(crate) fn extend(&mut self, other: Self) {
        for (reader, members) in other.0 {
            self.add(reader, members);
        }
    }

    /// Takes the reads of each safe reader that holds none here from `previous`.
    pub(crate) fn restore(&mut self, previous: &Self, is_safe: impl Fn(&SymbolIdentifier) -> bool) {
        for (reader, members) in previous.0.iter() {
            if is_safe(reader) && !self.0.contains_key(reader) {
                self.0.insert(*reader, members.to_vec());
            }
        }
    }

    pub(crate) fn remove(&mut self, reader: &SymbolIdentifier) {
        self.0.remove(reader);
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(&SymbolIdentifier) -> bool) {
        let left: Vec<SymbolIdentifier> =
            self.0.iter().map(|(reader, _)| *reader).filter(|reader| !keep(reader)).collect();
        for reader in left {
            self.0.remove(&reader);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each reader, with the members it read.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&SymbolIdentifier, &[SymbolIdentifier])> {
        self.0.iter()
    }

    pub(crate) fn settle(&mut self) {
        self.0.settle();
    }
}

/// The codebase's function-likes, which hand each method out through [`Self::get`] alone, so every read of one is
/// recorded. Writes and walks of the whole map reach the map it derefs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct FunctionLikes(mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>>);

impl FunctionLikes {
    #[must_use]
    pub fn get(&self, key: &(Word, Word)) -> Option<&crate::metadata::shared::Shared<FunctionLikeMetadata>> {
        record(*key);
        self.0.get(key)
    }

    #[must_use]
    pub fn contains_key(&self, key: &(Word, Word)) -> bool {
        record(*key);
        self.0.contains_key(key)
    }

    /// The map itself, for a walk that keeps the whole codebase in step and reads for no check.
    #[must_use]
    pub const fn map(
        &self,
    ) -> &mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> {
        &self.0
    }

    /// The map, without the record of what is read of it.
    #[must_use]
    pub fn into_map(self) -> mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> {
        self.0
    }
}

impl std::ops::Deref for FunctionLikes {
    type Target = mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for FunctionLikes {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl IntoIterator for FunctionLikes {
    type Item = ((Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>);
    type IntoIter = <mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'map> IntoIterator for &'map FunctionLikes {
    type Item = <&'map mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> as IntoIterator>::Item;
    type IntoIter = <&'map mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&self.0).into_iter()
    }
}

impl<'map> IntoIterator for &'map mut FunctionLikes {
    type Item = <&'map mut mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> as IntoIterator>::Item;
    type IntoIter = <&'map mut mago_word::StableMap<(Word, Word), crate::metadata::shared::Shared<FunctionLikeMetadata>> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&mut self.0).into_iter()
    }
}
