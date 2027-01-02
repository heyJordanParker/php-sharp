//! A `Map` or a `Set` built whole from a `List` or another table.
//!
//! Its room is known before its first entry, and a key another table holds brings the hash it was kept with.

use std::mem::ManuallyDrop;

use super::Entries;
use super::Entry;
use super::Key;
use super::Keyed;
use super::List;
use super::Reference;
use super::Slot;
use super::Text;
use super::counts;
use super::name_key;
use super::release;
use super::retain;

/// What a `List` holds and a `Map` can, each in a slot.
trait Value: Clone + 'static {
    const COUNTED: bool;

    /// The slot of the value, which is a holder of its own.
    fn slot(self) -> Slot;
}

impl Value for i64 {
    const COUNTED: bool = false;

    fn slot(self) -> Slot {
        [self.cast_unsigned(), 0]
    }
}

impl Value for bool {
    const COUNTED: bool = false;

    fn slot(self) -> Slot {
        [u64::from(self), 0]
    }
}

impl Value for Reference {
    const COUNTED: bool = true;

    fn slot(self) -> Slot {
        [ManuallyDrop::new(self).0.as_ptr() as u64, 0]
    }
}

/// What a `List` of keys holds.
trait Keyable: 'static {
    /// The key, whose holder stays the list.
    fn key(&self) -> ManuallyDrop<Key>;
}

impl Keyable for i64 {
    fn key(&self) -> ManuallyDrop<Key> {
        ManuallyDrop::new(Key::Word(*self))
    }
}

impl Keyable for Text {
    fn key(&self) -> ManuallyDrop<Key> {
        name_key(self)
    }
}

impl Entries {
    /// The place of the key, which is added with no value where the table doesn't have it, and whether it was.
    #[inline(always)]
    fn place_or_add(&mut self, key: &Key) -> (usize, bool) {
        let hash = Self::hash(key);
        if let Some(place) = self.place(hash, key) {
            return (place, false);
        }
        self.add(hash, key.clone(), [0; 2]);

        (self.listed.len() - 1, true)
    }

    fn kept(&self) -> impl Iterator<Item = &Entry> {
        self.listed.iter().filter(|entry| !entry.is_gone())
    }
}

impl Keyed {
    fn set_of<K>(keys: &[K]) -> Self
    where
        K: Keyable,
    {
        let mut set = Self::new(false);
        set.reserve(keys.len());
        let entries = set.own();
        for key in keys {
            entries.place_or_add(&key.key());
        }
        entries.fit();

        set
    }

    /// The elements of this `Set`, then those of `other` it doesn't have.
    fn united(&self, other: &Self) -> Self {
        if other.is_empty() {
            return self.clone();
        }
        let mut set = Self::new(false);
        set.reserve(self.len() + other.len());
        let entries = set.own();
        for entry in self.entries().kept() {
            entries.add(entry.chained(), entry.key().clone(), [0; 2]);
        }
        for entry in other.entries().kept() {
            let (hash, key) = (entry.chained(), entry.key());
            if entries.place(hash, &key).is_none() {
                entries.add(hash, key.clone(), [0; 2]);
            }
        }
        entries.fit();

        set
    }

    /// The elements of this `Set` that `other` has, or with `has` false those it lacks.
    fn shared_with(&self, other: &Self, has: bool) -> Self {
        let mut set = Self::new(false);
        set.reserve(if has { self.len().min(other.len()) } else { self.len() });
        let entries = set.own();
        for entry in self.entries().kept() {
            let (hash, key) = (entry.chained(), entry.key());
            if other.entries().place(hash, &key).is_some() == has {
                entries.add(hash, key.clone(), [0; 2]);
            }
        }
        entries.fit();

        set
    }

    fn is_inside(&self, other: &Self) -> bool {
        self.len() <= other.len()
            && self.entries().kept().all(|entry| other.entries().place(entry.chained(), &entry.key()).is_some())
    }

    /// The entries `kept` says true of, one for each in turn.
    fn filtered(&self, kept: &[bool]) -> Self {
        let source = self.entries();
        let (counted, mixed) = (source.counted, source.mixed);
        let mut table = if mixed { Self::of_mixed() } else { Self::new(counted) };
        // A table that can be in a cycle stays one, whatever is left in it.
        if mixed && self.0.header().table.get().visit.is_some() {
            table.colour();
        }
        table.reserve(kept.iter().filter(|&&kept| kept).count());
        let entries = table.own();
        for (entry, _) in source.kept().zip(kept).filter(|(_, kept)| **kept) {
            if counts(counted, mixed, entry.value) {
                retain(entry.value);
            }
            entries.add(entry.chained(), entry.key().clone(), entry.value);
        }

        table
    }

    /// Each of the `values` under the key beside it, the last one under a key that more of them have.
    fn associated<T, K>(values: &[T], keys: &[K]) -> Self
    where
        T: Value,
        K: Keyable,
    {
        let mut table = Self::new(T::COUNTED);
        table.reserve(values.len());
        let entries = table.own();
        for (value, key) in values.iter().zip(keys) {
            let (place, _) = entries.place_or_add(&key.key());
            let before = std::mem::replace(&mut entries.listed[place].value, value.clone().slot());
            if T::COUNTED {
                release(before);
            }
        }
        entries.fit();

        table
    }

    /// The `List` of the `values` under each key beside them.
    fn grouped<T, K>(values: &[T], keys: &[K]) -> Self
    where
        T: Value,
        K: Keyable,
    {
        let mut table = Self::new(true);
        let entries = table.own();
        let mut sizes: Vec<usize> = Vec::new();
        // No entry goes, so a key's place numbers its group.
        let groups: Vec<usize> = keys
            .iter()
            .map(|key| {
                let (place, added) = entries.place_or_add(&key.key());
                if added {
                    sizes.push(0);
                }
                sizes[place] += 1;

                place
            })
            .collect();
        let mut lists: Vec<Vec<T>> = sizes.into_iter().map(Vec::with_capacity).collect();
        for (value, group) in values.iter().zip(groups) {
            lists[group].push(value.clone());
        }
        for (entry, list) in entries.listed.iter_mut().zip(lists) {
            entry.value = List::new(list).0.slot();
        }

        table
    }

    /// Each of the `values` under its place.
    fn numbered<T>(values: &[T]) -> Self
    where
        T: Value,
    {
        let mut table = Self::new(T::COUNTED);
        table.fill(values.iter().enumerate().map(|(place, value)| (Key::Word(place as i64), value.clone().slot())));

        table
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_of_ints(keys: ManuallyDrop<List<i64>>) -> Keyed {
    Keyed::set_of(&keys)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_of_texts(keys: ManuallyDrop<List<Text>>) -> Keyed {
    Keyed::set_of(&keys)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_union(set: ManuallyDrop<Keyed>, other: ManuallyDrop<Keyed>) -> Keyed {
    set.united(&other)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_intersect(set: ManuallyDrop<Keyed>, other: ManuallyDrop<Keyed>) -> Keyed {
    set.shared_with(&other, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_subtract(set: ManuallyDrop<Keyed>, other: ManuallyDrop<Keyed>) -> Keyed {
    set.shared_with(&other, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_is_subset(set: ManuallyDrop<Keyed>, other: ManuallyDrop<Keyed>) -> bool {
    set.is_inside(&other)
}

/// The entries of the table that `kept` says true of, one for each in the order they were added.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_filtered(table: ManuallyDrop<Keyed>, kept: ManuallyDrop<List<bool>>) -> Keyed {
    table.filtered(&kept)
}

/// The functions that build a `Map` of a `List`'s values by the keys beside them.
macro_rules! by_keys {
    ($($associated:ident $grouped:ident $element:ty, $key:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $associated(values: ManuallyDrop<List<$element>>, keys: ManuallyDrop<List<$key>>) -> Keyed {
            Keyed::associated(&values, &keys)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $grouped(values: ManuallyDrop<List<$element>>, keys: ManuallyDrop<List<$key>>) -> Keyed {
            Keyed::grouped(&values, &keys)
        }
    )* };
}

by_keys! {
    sharp_list_associated_words_by_ints sharp_list_grouped_words_by_ints i64, i64;
    sharp_list_associated_bytes_by_ints sharp_list_grouped_bytes_by_ints bool, i64;
    sharp_list_associated_references_by_ints sharp_list_grouped_references_by_ints Reference, i64;
    sharp_list_associated_words_by_texts sharp_list_grouped_words_by_texts i64, Text;
    sharp_list_associated_bytes_by_texts sharp_list_grouped_bytes_by_texts bool, Text;
    sharp_list_associated_references_by_texts sharp_list_grouped_references_by_texts Reference, Text;
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_numbered_words(values: ManuallyDrop<List<i64>>) -> Keyed {
    Keyed::numbered(&values)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_numbered_bytes(values: ManuallyDrop<List<bool>>) -> Keyed {
    Keyed::numbered(&values)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_numbered_references(values: ManuallyDrop<List<Reference>>) -> Keyed {
    Keyed::numbered(&values)
}
