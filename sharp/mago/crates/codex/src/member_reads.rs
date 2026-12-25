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

/// Each reader and the member it read, since this thread last gave them.
#[must_use]
pub fn take() -> HashSet<(SymbolIdentifier, SymbolIdentifier)> {
    READS.with_borrow_mut(|reads| std::mem::take(&mut reads.made))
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
            reads.made.insert((reader, member));
        }
    });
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
