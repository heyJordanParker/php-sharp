//! How a map of lists of names, as the references of a codebase are, encodes as one run of numbers.
//!
//! Under the table of [`Word::with_indexes`] each name is its index there, so the map is a list of whole numbers of four
//! bytes each, which decodes many times as fast as a value for each name. With no table it encodes as any map does.

use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;

use mago_hash::HashMap;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;

use crate::StableMap;
use crate::Word;

/// A name of one word or of several.
pub trait Name: Copy + Eq + Hash + Ord {
    /// How many words it has.
    const WORDS: usize;

    /// Gives each of its words to `take`.
    fn words(self, take: impl FnMut(Word));

    /// The name `words` give, which are [`Self::WORDS`] many.
    fn of(words: &[Word]) -> Option<Self>;
}

impl Name for Word {
    const WORDS: usize = 1;

    fn words(self, mut take: impl FnMut(Word)) {
        take(self);
    }

    fn of(words: &[Word]) -> Option<Self> {
        words.first().copied()
    }
}

impl Name for (Word, Word) {
    const WORDS: usize = 2;

    fn words(self, mut take: impl FnMut(Word)) {
        take(self.0);
        take(self.1);
    }

    fn of(words: &[Word]) -> Option<Self> {
        match words {
            [first, second] => Some((*first, *second)),
            _ => None,
        }
    }
}

/// Serializes `lists` in the order of their names.
///
/// # Errors
///
/// Returns the serializer's error.
#[allow(clippy::little_endian_bytes)]
pub fn serialize<K, S>(lists: &StableMap<K, Vec<(Word, Word)>>, serializer: S) -> Result<S::Ok, S::Error>
where
    K: Name + Serialize,
    S: Serializer,
{
    let mut ordered: Vec<(&K, &Vec<(Word, Word)>)> = lists.iter().collect();
    ordered.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    let bytes = Word::indexing(|index| {
        let mut bytes = Vec::with_capacity(4 * ordered.iter().map(|(_, list)| 3 + 2 * list.len()).sum::<usize>());
        let mut number = |number: usize| {
            bytes.extend(u32::try_from(number).unwrap_or(u32::MAX).to_le_bytes());
        };
        for (name, list) in &ordered {
            name.words(|word| number(index(word)));
            number(list.len());
            for item in *list {
                item.words(|word| number(index(word)));
            }
        }

        bytes
    });

    match bytes {
        Some(bytes) => serializer.serialize_bytes(&bytes),
        None => lists.serialize(serializer),
    }
}

/// Deserializes what [`serialize`] wrote.
///
/// # Errors
///
/// Returns the deserializer's error, and one for bytes [`serialize`] never writes.
pub fn deserialize<'de, K, D>(deserializer: D) -> Result<StableMap<K, Vec<(Word, Word)>>, D::Error>
where
    K: Name + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let Some(words) = Word::current_table() else {
        return StableMap::deserialize(deserializer);
    };

    struct Lists<K>(std::sync::Arc<[Word]>, PhantomData<K>);

    impl<K: Name> serde::de::Visitor<'_> for Lists<K> {
        type Value = StableMap<K, Vec<(Word, Word)>>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("lists of names")
        }

        fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            read(&self.0, bytes).ok_or_else(|| E::custom("a list names a word outside its part's table"))
        }
    }

    deserializer.deserialize_bytes(Lists(words, PhantomData))
}

/// The lists `bytes` hold, whose numbers are places in `words`, or none when they hold no whole list.
#[allow(clippy::little_endian_bytes)]
fn read<K: Name>(words: &[Word], bytes: &[u8]) -> Option<StableMap<K, Vec<(Word, Word)>>> {
    let (numbers, []) = bytes.as_chunks::<4>() else {
        return None;
    };
    let word = |number: &[u8; 4]| words.get(u32::from_le_bytes(*number) as usize).copied();
    let mut lists = HashMap::default();
    let mut rest = numbers;
    while !rest.is_empty() {
        let (name, after) = rest.split_at_checked(K::WORDS)?;
        let ([first, second], count) = ([name.first()?, name.last()?], after.first()?);
        let name = K::of(&[word(first)?, word(second)?][..K::WORDS])?;
        let count = u32::from_le_bytes(*count) as usize;
        let (items, next) = after[1..].split_at_checked(count.checked_mul(2)?)?;
        let list: Option<Vec<(Word, Word)>> =
            items.as_chunks::<2>().0.iter().map(|[first, second]| Some((word(first)?, word(second)?))).collect();
        lists.insert(name, list?);
        rest = next;
    }

    Some(lists.into())
}
