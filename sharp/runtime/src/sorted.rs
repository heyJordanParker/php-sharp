//! The order of a few values of the runtime's own, which no program asked to sort.

/// Sorts the values by what `key` gives for each, and keeps the order of those that give the same.
pub fn sort_by<T, K: Ord>(values: &mut [T], key: impl FnMut(&T) -> K) {
    values.sort_by_cached_key(key);
}
