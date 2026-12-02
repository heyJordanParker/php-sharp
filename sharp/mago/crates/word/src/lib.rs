//! A byte-string interning library for the Mago ecosystem.
//!
//! Provides [`Word`], a `Copy` handle that backs every interned byte sequence. Two
//! `Word`s with identical content always compare equal and hash equal; their bit
//! pattern is canonical, which keeps equality and hashing in O(1).
//!
//! On top of [`Word`] this crate provides a collection of zero-allocation utilities
//! mirroring the `mago_atom` API surface — ASCII case folding, fully-qualified-name
//! lowercasing, SIMD-accelerated case-insensitive prefix matching, integer/float
//! formatting, and a [`concat_word!`] macro for stack-allocated concatenation.
//!
//! # Features
//!
//! - `sso` *(default)* — enables small-string optimization. With this on, sequences
//!   up to [`INLINE_CAPACITY`] are stored inline in the 16-byte handle and never
//!   touch the global arena. Disabling this feature falls back to pure interning,
//!   where every `Word` is a pointer.
//!
//! # Example
//!
//! ```
//! use mago_word::Word;
//! use mago_word::ascii_lowercase_word;
//!
//! let s1 = Word::new(b"Hello");
//! let s2 = ascii_lowercase_word(b"Hello");
//! assert_eq!(s2.as_bytes(), b"hello");
//! ```

#![deny(unsafe_op_in_unsafe_fn)]

mod bumpalloc;
mod interner;
#[cfg(feature = "serde")]
pub mod table;
mod util;
mod word;

use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::BuildHasher;
use std::hash::Hash;
use std::ops::Deref;
use std::ops::DerefMut;

use foldhash::fast::FixedState;

pub use crate::util::*;
#[cfg(feature = "sso")]
pub use crate::word::INLINE_CAPACITY;
pub use crate::word::Word;

/// A `HashMap` that encodes in the `Ord` order of its keys.
///
/// No code may depend on its iteration order, so two equal maps encode to the same bytes, whatever order their tables
/// iterate in. Every read and write goes through the map it derefs to.
#[derive(Clone, Debug)]
pub struct StableMap<K, V, S>(HashMap<K, V, S>);

/// A `HashSet` that encodes in the `Ord` order of its items.
///
/// No code may depend on its iteration order, so two equal sets encode to the same bytes, whatever order their tables
/// iterate in. Every read and write goes through the set it derefs to.
#[derive(Clone, Debug)]
pub struct StableSet<T, S>(HashSet<T, S>);

/// A [`StableMap`] keyed by [`Word`], using a fast non-cryptographic hasher.
pub type WordMap<V> = StableMap<Word, V, FixedState>;

/// A [`StableSet`] of [`Word`]s, using a fast non-cryptographic hasher.
pub type WordSet = StableSet<Word, FixedState>;

impl<K, V, S> PartialEq for StableMap<K, V, S>
where
    K: Eq + Hash,
    V: PartialEq,
    S: BuildHasher,
{
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<K, V, S> Eq for StableMap<K, V, S>
where
    K: Eq + Hash,
    V: Eq,
    S: BuildHasher,
{
}

impl<T, S> PartialEq for StableSet<T, S>
where
    T: Eq + Hash,
    S: BuildHasher,
{
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T, S> Eq for StableSet<T, S>
where
    T: Eq + Hash,
    S: BuildHasher,
{
}

impl<K, V, S> Default for StableMap<K, V, S>
where
    S: Default,
{
    fn default() -> Self {
        Self(HashMap::default())
    }
}

impl<T, S> Default for StableSet<T, S>
where
    S: Default,
{
    fn default() -> Self {
        Self(HashSet::default())
    }
}

impl<K, V, S> StableMap<K, V, S> {
    /// The map, as a `HashMap`.
    #[must_use]
    pub fn into_inner(self) -> HashMap<K, V, S> {
        self.0
    }

    /// The map's keys, in the map's order.
    pub fn into_keys(self) -> std::collections::hash_map::IntoKeys<K, V> {
        self.0.into_keys()
    }

    /// The map's values, in the map's order.
    pub fn into_values(self) -> std::collections::hash_map::IntoValues<K, V> {
        self.0.into_values()
    }
}

impl<T, S> StableSet<T, S> {
    /// An empty set with room for `capacity` items, which hashes with `hasher`.
    #[must_use]
    pub fn with_capacity_and_hasher(capacity: usize, hasher: S) -> Self {
        Self(HashSet::with_capacity_and_hasher(capacity, hasher))
    }

    /// The set, as a `HashSet`.
    #[must_use]
    pub fn into_inner(self) -> HashSet<T, S> {
        self.0
    }
}

impl<K, V, S> Deref for StableMap<K, V, S> {
    type Target = HashMap<K, V, S>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<K, V, S> DerefMut for StableMap<K, V, S> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<T, S> Deref for StableSet<T, S> {
    type Target = HashSet<T, S>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T, S> DerefMut for StableSet<T, S> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<K, V, S> From<HashMap<K, V, S>> for StableMap<K, V, S> {
    fn from(map: HashMap<K, V, S>) -> Self {
        Self(map)
    }
}

impl<T, S> From<HashSet<T, S>> for StableSet<T, S> {
    fn from(set: HashSet<T, S>) -> Self {
        Self(set)
    }
}

impl<K, V, S> FromIterator<(K, V)> for StableMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher + Default,
{
    fn from_iter<I>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
    {
        Self(HashMap::from_iter(entries))
    }
}

impl<T, S> FromIterator<T> for StableSet<T, S>
where
    T: Eq + Hash,
    S: BuildHasher + Default,
{
    fn from_iter<I>(items: I) -> Self
    where
        I: IntoIterator<Item = T>,
    {
        Self(HashSet::from_iter(items))
    }
}

impl<K, V, S> Extend<(K, V)> for StableMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher,
{
    fn extend<I>(&mut self, entries: I)
    where
        I: IntoIterator<Item = (K, V)>,
    {
        self.0.extend(entries);
    }
}

impl<'map, K, V, S> Extend<(&'map K, &'map V)> for StableMap<K, V, S>
where
    K: Eq + Hash + Copy,
    V: Copy,
    S: BuildHasher,
{
    fn extend<I>(&mut self, entries: I)
    where
        I: IntoIterator<Item = (&'map K, &'map V)>,
    {
        self.0.extend(entries);
    }
}

impl<T, S> Extend<T> for StableSet<T, S>
where
    T: Eq + Hash,
    S: BuildHasher,
{
    fn extend<I>(&mut self, items: I)
    where
        I: IntoIterator<Item = T>,
    {
        self.0.extend(items);
    }
}

impl<'set, T, S> Extend<&'set T> for StableSet<T, S>
where
    T: Eq + Hash + Copy,
    S: BuildHasher,
{
    fn extend<I>(&mut self, items: I)
    where
        I: IntoIterator<Item = &'set T>,
    {
        self.0.extend(items);
    }
}

impl<K, V, S> IntoIterator for StableMap<K, V, S> {
    type Item = (K, V);
    type IntoIter = std::collections::hash_map::IntoIter<K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'map, K, V, S> IntoIterator for &'map StableMap<K, V, S> {
    type Item = (&'map K, &'map V);
    type IntoIter = std::collections::hash_map::Iter<'map, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'map, K, V, S> IntoIterator for &'map mut StableMap<K, V, S> {
    type Item = (&'map K, &'map mut V);
    type IntoIter = std::collections::hash_map::IterMut<'map, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl<T, S> IntoIterator for StableSet<T, S> {
    type Item = T;
    type IntoIter = std::collections::hash_set::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'set, T, S> IntoIterator for &'set StableSet<T, S> {
    type Item = &'set T;
    type IntoIter = std::collections::hash_set::Iter<'set, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

#[cfg(feature = "serde")]
impl<K, V, S> serde::Serialize for StableMap<K, V, S>
where
    K: serde::Serialize + Ord,
    V: serde::Serialize,
{
    fn serialize<Z>(&self, serializer: Z) -> Result<Z::Ok, Z::Error>
    where
        Z: serde::Serializer,
    {
        let mut entries: Vec<(&K, &V)> = self.0.iter().collect();
        entries.sort_unstable_by_key(|(key, _)| *key);

        serializer.collect_map(entries)
    }
}

#[cfg(feature = "serde")]
impl<T, S> serde::Serialize for StableSet<T, S>
where
    T: serde::Serialize + Ord,
{
    fn serialize<Z>(&self, serializer: Z) -> Result<Z::Ok, Z::Error>
    where
        Z: serde::Serializer,
    {
        let mut items: Vec<&T> = self.0.iter().collect();
        items.sort_unstable();

        serializer.collect_seq(items)
    }
}

#[cfg(feature = "serde")]
impl<'de, K, V, S> serde::Deserialize<'de> for StableMap<K, V, S>
where
    K: serde::Deserialize<'de> + Eq + Hash,
    V: serde::Deserialize<'de>,
    S: BuildHasher + Default,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        HashMap::deserialize(deserializer).map(Self)
    }
}

#[cfg(feature = "serde")]
impl<'de, T, S> serde::Deserialize<'de> for StableSet<T, S>
where
    T: serde::Deserialize<'de> + Eq + Hash,
    S: BuildHasher + Default,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        HashSet::deserialize(deserializer).map(Self)
    }
}

/// Interns `bytes` and returns its canonical [`Word`]. Convenience wrapper over
/// [`Word::new`].
#[inline]
#[must_use]
pub fn word(bytes: impl AsRef<[u8]>) -> Word {
    Word::new(bytes.as_ref())
}
