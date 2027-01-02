//! The lists of names an analysis makes by a name, which most analyses change few of.

use std::sync::Arc;

use mago_hash::HashMap;
use mago_word::lists::Name;
use mago_word::lists::SortedLists;

use crate::symbol::SymbolIdentifier;

/// Lists of symbols and members by what made each, as the last analysis left them, with those changed since beside them.
///
/// Every copy shares the lists its original held, and holds alone what it changed. So a copy costs what was changed
/// before it, as does comparing it with its original, and an edit of one file copies and compares no other file's.
#[derive(Debug, Clone)]
pub struct Lists<K> {
    last: Option<Arc<SortedLists<K>>>,
    /// The list of each name whose list is another now, or none when it has none.
    changed: HashMap<K, Option<Vec<SymbolIdentifier>>>,
    count: usize,
}

impl<K> Default for Lists<K> {
    fn default() -> Self {
        Self { last: None, changed: HashMap::default(), count: 0 }
    }
}

impl<K: Name> PartialEq for Lists<K> {
    fn eq(&self, other: &Self) -> bool {
        if self.count != other.count || self.count == 0 {
            return self.count == other.count;
        }
        if self.last.as_ref().map(Arc::as_ptr) == other.last.as_ref().map(Arc::as_ptr) {
            let mut changed = self.changed.keys().chain(other.changed.keys());

            return changed.all(|name| self.get(name) == other.get(name));
        }
        if self.changed.is_empty() && other.changed.is_empty() {
            return self.last == other.last;
        }

        self.iter().all(|(name, list)| other.get(name) == Some(list))
    }
}

impl<K: Name> Eq for Lists<K> {}

impl<K: Name> Lists<K> {
    #[must_use]
    pub fn get(&self, name: &K) -> Option<&[SymbolIdentifier]> {
        match self.changed.get(name) {
            Some(list) => list.as_deref(),
            None => self.last.as_ref()?.get(name),
        }
    }

    #[must_use]
    pub fn contains_key(&self, name: &K) -> bool {
        self.get(name).is_some()
    }

    /// Gives `name` the list `list`, in place of any it has.
    pub fn insert(&mut self, name: K, list: Vec<SymbolIdentifier>) {
        if !self.contains_key(&name) {
            self.count += 1;
        }
        self.changed.insert(name, Some(list));
    }

    /// The list of `name` to change, an empty one when it has none.
    pub fn of(&mut self, name: K) -> &mut Vec<SymbolIdentifier> {
        let Self { last, changed, count } = self;
        let list = changed.entry(name).or_insert_with(|| last.as_ref()?.get(&name).map(<[_]>::to_vec));

        list.get_or_insert_with(|| {
            *count += 1;

            Vec::new()
        })
    }

    /// Takes the list of `name` away, and gives it.
    pub fn remove(&mut self, name: &K) -> Option<Vec<SymbolIdentifier>> {
        let last = self.last.as_ref().and_then(|last| last.get(name));
        let removed = match self.changed.get_mut(name) {
            Some(list) if last.is_some() => list.take(),
            Some(_) => self.changed.remove(name).flatten(),
            None => {
                let list = last?.to_vec();
                self.changed.insert(*name, None);

                Some(list)
            }
        };
        self.count -= usize::from(removed.is_some());

        removed
    }

    /// Each list by its name.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &[SymbolIdentifier])> {
        self.unchanged_lists().chain(self.changed_lists())
    }

    fn unchanged_lists(&self) -> impl Iterator<Item = (&K, &[SymbolIdentifier])> {
        let last = self.last.iter().flat_map(|last| last.iter());

        last.filter(|(name, _)| self.changed.is_empty() || !self.changed.contains_key(name))
    }

    fn changed_lists(&self) -> impl Iterator<Item = (&K, &[SymbolIdentifier])> {
        self.changed.iter().filter_map(|(name, list)| Some((name, list.as_deref()?)))
    }

    /// Each list whose name `part` orders as equal, where it orders the names as they stand in order.
    pub fn range(&self, part: impl Fn(&K) -> std::cmp::Ordering) -> Vec<(&K, &[SymbolIdentifier])> {
        let mut lists = self.last.as_ref().map(|last| last.range(&part)).unwrap_or_default();
        lists.retain(|(name, _)| !self.changed.contains_key(name));
        lists.extend(self.changed_lists().filter(|(name, _)| part(name).is_eq()));

        lists
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Each list by its name, in the names' order.
    fn in_order(&self) -> SortedLists<K> {
        let mut changed: Vec<(&K, &[SymbolIdentifier])> = self.changed_lists().collect();
        changed.sort_unstable_by_key(|(name, _)| **name);
        let mut changed = changed.into_iter().peekable();
        let mut unchanged = self.unchanged_lists().peekable();
        let ordered = std::iter::from_fn(|| match (unchanged.peek(), changed.peek()) {
            (Some((left, _)), Some((right, _))) if left > right => changed.next(),
            (Some(_), _) => unchanged.next(),
            (None, _) => changed.next(),
        });

        SortedLists::from_ordered(ordered.map(|(name, list)| (*name, list)))
    }

    /// Lays the changed lists among the last ones once they are many, so a copy made from now on shares them too.
    pub fn settle(&mut self) {
        if self.changed.len() * 4 > self.last.as_ref().map_or(0, |last| last.len()) {
            *self = Self::from(self.in_order());
        }
    }
}

impl<K> From<SortedLists<K>> for Lists<K> {
    fn from(lists: SortedLists<K>) -> Self {
        Self { count: lists.len(), last: Some(Arc::new(lists)), changed: HashMap::default() }
    }
}

impl<K: Name> std::ops::Index<&K> for Lists<K> {
    type Output = [SymbolIdentifier];

    #[allow(clippy::expect_used, reason = "an index panics where a map's does")]
    fn index(&self, name: &K) -> &Self::Output {
        self.get(name).expect("the lists hold one of the name")
    }
}

impl<K: Name> IntoIterator for Lists<K> {
    type Item = (K, Vec<SymbolIdentifier>);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        let mut lists: Vec<Self::Item> = self.unchanged_lists().map(|(name, list)| (*name, list.to_vec())).collect();
        lists.extend(self.changed.into_iter().filter_map(|(name, list)| Some((name, list?))));

        lists.into_iter()
    }
}

#[cfg(feature = "serde")]
impl<K: Name + serde::Serialize> serde::Serialize for Lists<K> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match &self.last {
            Some(last) if self.changed.is_empty() => last.serialize(serializer),
            _ => self.in_order().serialize(serializer),
        }
    }
}

#[cfg(feature = "serde")]
impl<'de, K: Name + serde::Deserialize<'de>> serde::Deserialize<'de> for Lists<K> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        SortedLists::deserialize(deserializer).map(Self::from)
    }
}
