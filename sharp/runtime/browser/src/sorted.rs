//! The order of a few values of the runtime's own, which no program asked to sort. Rust's sort is made for long lists,
//! and takes more bytes than what calls it.

/// Sorts the values by what `key` gives for each, and keeps the order of those that give the same.
pub fn sort_by<T, K: Ord>(values: &mut [T], mut key: impl FnMut(&T) -> K) {
    let mut keys: Vec<K> = Vec::with_capacity(values.len());
    for place in 0..values.len() {
        let held = key(&values[place]);
        let at = keys.partition_point(|one| *one <= held);
        keys.insert(at, held);
        values[at..=place].rotate_right(1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn values_of_one_key_keep_their_order() {
        let mut values = [(3, 'a'), (1, 'b'), (3, 'c'), (2, 'd'), (1, 'e')];

        super::sort_by(&mut values, |(key, _)| *key);

        assert_eq!(values, [(1, 'b'), (1, 'e'), (2, 'd'), (3, 'a'), (3, 'c')]);
    }
}
