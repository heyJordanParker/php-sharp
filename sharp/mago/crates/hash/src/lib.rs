//! The workspace's hash map and set types. Each hashes with foldhash's [`FixedState`], one seed on every run, so a map
//! or set iterates in the same order on every run, and what Mago encodes, prints or compares from one is the same for
//! the same input. Every other `HashMap` and `HashSet` is a disallowed type in the workspace's `clippy.toml`.

pub use foldhash::fast::FixedState;

/// A hash map that iterates in the same order on every run.
#[expect(clippy::disallowed_types, reason = "the workspace's one definition of its hash types")]
pub type HashMap<K, V> = std::collections::HashMap<K, V, FixedState>;

/// A hash set that iterates in the same order on every run.
#[expect(clippy::disallowed_types, reason = "the workspace's one definition of its hash types")]
pub type HashSet<T> = std::collections::HashSet<T, FixedState>;

/// `new` and `with_capacity` for a [`HashMap`], which `std` gives only a map of its own seed.
pub trait HashMapExt {
    /// An empty map.
    fn new() -> Self;

    /// An empty map with room for at least `capacity` entries.
    fn with_capacity(capacity: usize) -> Self;
}

#[expect(clippy::implicit_hasher, reason = "it builds the workspace's one hasher, FixedState")]
impl<K, V> HashMapExt for HashMap<K, V> {
    #[inline]
    fn new() -> Self {
        Self::with_hasher(FixedState::default())
    }

    #[inline]
    fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity_and_hasher(capacity, FixedState::default())
    }
}

/// `new` and `with_capacity` for a [`HashSet`], which `std` gives only a set of its own seed.
pub trait HashSetExt {
    /// An empty set.
    fn new() -> Self;

    /// An empty set with room for at least `capacity` values.
    fn with_capacity(capacity: usize) -> Self;
}

#[expect(clippy::implicit_hasher, reason = "it builds the workspace's one hasher, FixedState")]
impl<T> HashSetExt for HashSet<T> {
    #[inline]
    fn new() -> Self {
        Self::with_hasher(FixedState::default())
    }

    #[inline]
    fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity_and_hasher(capacity, FixedState::default())
    }
}
