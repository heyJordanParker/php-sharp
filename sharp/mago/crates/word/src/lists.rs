//! Lists of names by a name, as the references of a codebase are, which are held and encoded as three runs: the names
//! in order, where the list of each ends, and the items of every list, one list after the other.
//!
//! So thousands of lists are three allocations, and under the table of [`Word::with_indexes`], where each name is its
//! index, they decode as three runs of whole numbers of four bytes each. With no table they encode as any map does.

#[cfg(feature = "serde")]
use std::fmt;
use std::hash::Hash;
#[cfg(feature = "serde")]
use std::marker::PhantomData;
use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use mago_hash::HashMap;
#[cfg(feature = "serde")]
use serde::Deserialize;
#[cfg(feature = "serde")]
use serde::Deserializer;
#[cfg(feature = "serde")]
use serde::Serialize;
#[cfg(feature = "serde")]
use serde::Serializer;

#[cfg(feature = "serde")]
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

/// How many searches of the names' order [`SortedLists::get`] makes before it makes a table of them, which costs as much.
const SEARCHES: usize = 512;

/// The lists, which nothing changes.
#[derive(Debug)]
pub struct SortedLists<K> {
    /// The name of each list, in order.
    names: Vec<K>,
    /// Where each list ends among the items. It starts where the one before it ends.
    ends: Vec<u32>,
    items: Vec<(Word, Word)>,
    /// The place of each name, once many were searched for.
    places: OnceLock<HashMap<K, usize>>,
    searches: AtomicUsize,
}

impl<K> Default for SortedLists<K> {
    fn default() -> Self {
        Self::of(Vec::new(), Vec::new(), Vec::new())
    }
}

impl<K: PartialEq> PartialEq for SortedLists<K> {
    fn eq(&self, other: &Self) -> bool {
        self.names == other.names && self.ends == other.ends && self.items == other.items
    }
}

impl<K: Eq> Eq for SortedLists<K> {}

impl<K> SortedLists<K> {
    fn of(names: Vec<K>, ends: Vec<u32>, items: Vec<(Word, Word)>) -> Self {
        Self { names, ends, items, places: OnceLock::new(), searches: AtomicUsize::new(0) }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The list at `place`, whose name is the one there.
    fn at(&self, place: usize) -> &[(Word, Word)] {
        let start = if place == 0 { 0 } else { self.ends[place - 1] as usize };

        &self.items[start..self.ends[place] as usize]
    }

    /// Each list by its name, in the names' order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &[(Word, Word)])> {
        self.names.iter().enumerate().map(|(place, name)| (name, self.at(place)))
    }
}

impl<K: Name> SortedLists<K> {
    /// The lists `ordered` gives, in the order of their names.
    ///
    /// # Panics
    ///
    /// Panics when they hold more than 4 billion items.
    #[allow(clippy::expect_used, reason = "no codebase makes 4 billion references")]
    pub fn from_ordered<'list>(ordered: impl IntoIterator<Item = (K, &'list [(Word, Word)])>) -> Self {
        let (mut names, mut ends, mut items) = (Vec::new(), Vec::new(), Vec::new());
        for (name, list) in ordered {
            names.push(name);
            items.extend_from_slice(list);
            ends.push(u32::try_from(items.len()).expect("fewer than 4 billion items"));
        }
        debug_assert!(names.is_sorted());

        Self::of(names, ends, items)
    }

    /// The list of `name`.
    #[must_use]
    pub fn get(&self, name: &K) -> Option<&[(Word, Word)]> {
        if self.names.is_empty() {
            return None;
        }
        let place = if self.places.get().is_none() && self.searches.fetch_add(1, Ordering::Relaxed) < SEARCHES {
            self.names.binary_search(name).ok()
        } else {
            let places = || self.names.iter().enumerate().map(|(place, name)| (*name, place)).collect();

            self.places.get_or_init(places).get(name).copied()
        };

        place.map(|place| self.at(place))
    }

    /// Each list whose name `part` orders as equal, where it orders the names as they stand.
    #[must_use]
    pub fn range(&self, part: impl Fn(&K) -> std::cmp::Ordering) -> Vec<(&K, &[(Word, Word)])> {
        let start = self.names.partition_point(|name| part(name).is_lt());
        let end = start + self.names[start..].partition_point(|name| part(name).is_eq());

        (start..end).map(|place| (&self.names[place], self.at(place))).collect()
    }
}

/// Serializes as a map of the lists does, or as the three runs under a table of words.
#[cfg(feature = "serde")]
impl<K: Name + Serialize> Serialize for SortedLists<K> {
    #[allow(clippy::little_endian_bytes)]
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let bytes = Word::indexing(|index| {
            let numbers = 1 + self.names.len() * (K::WORDS + 1) + self.items.len() * 2;
            let mut bytes = Vec::with_capacity(4 * numbers);
            let mut number = |number: usize| {
                bytes.extend(u32::try_from(number).unwrap_or(u32::MAX).to_le_bytes());
            };
            number(self.names.len());
            for name in &self.names {
                name.words(|word| number(index(word)));
            }
            for end in &self.ends {
                number(*end as usize);
            }
            for item in &self.items {
                item.words(|word| number(index(word)));
            }

            bytes
        });

        match bytes {
            Some(bytes) => serializer.serialize_bytes(&bytes),
            None => serializer.collect_map(self.iter()),
        }
    }
}

/// Deserializes what the lists serialized as.
#[cfg(feature = "serde")]
impl<'de, K: Name + Deserialize<'de>> Deserialize<'de> for SortedLists<K> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let Some(words) = Word::current_table() else {
            let lists = StableMap::<K, Vec<(Word, Word)>>::deserialize(deserializer)?;
            let mut ordered: Vec<(K, &[(Word, Word)])> = lists.iter().map(|(name, list)| (*name, &**list)).collect();
            ordered.sort_unstable_by_key(|(name, _)| *name);

            return Ok(Self::from_ordered(ordered));
        };

        struct Runs<K>(std::sync::Arc<[Word]>, PhantomData<K>);

        impl<K: Name> serde::de::Visitor<'_> for Runs<K> {
            type Value = SortedLists<K>;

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

        deserializer.deserialize_bytes(Runs(words, PhantomData))
    }
}

/// The lists whose runs `bytes` hold, whose numbers are places in `words`, or none when they hold no whole lists.
#[cfg(feature = "serde")]
#[allow(clippy::little_endian_bytes)]
fn read<K: Name>(words: &[Word], bytes: &[u8]) -> Option<SortedLists<K>> {
    let (numbers, []) = bytes.as_chunks::<4>() else {
        return None;
    };
    let word = |number: &[u8; 4]| words.get(u32::from_le_bytes(*number) as usize).copied();
    let (count, rest) = numbers.split_first()?;
    let count = u32::from_le_bytes(*count) as usize;
    let (names, rest) = rest.split_at_checked(count.checked_mul(K::WORDS)?)?;
    let (ends, items) = rest.split_at_checked(count)?;
    let name = |numbers: &[[u8; 4]]| K::of(&[word(numbers.first()?)?, word(numbers.last()?)?][..K::WORDS]);
    let names: Vec<K> = names.chunks_exact(K::WORDS).map(name).collect::<Option<_>>()?;
    let ends: Vec<u32> = ends.iter().map(|end| u32::from_le_bytes(*end)).collect();
    let (items, []) = items.as_chunks::<2>() else {
        return None;
    };
    let items: Vec<(Word, Word)> =
        items.iter().map(|[first, second]| Some((word(first)?, word(second)?))).collect::<Option<_>>()?;
    let is_whole = ends.is_sorted() && ends.last().map_or(0, |end| *end as usize) == items.len();

    is_whole.then(|| SortedLists::of(names, ends, items))
}
