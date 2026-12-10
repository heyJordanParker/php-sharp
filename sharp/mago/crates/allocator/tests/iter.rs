use mago_allocator::collections::HashMap;
use mago_allocator::collections::HashSet;
use mago_allocator::vec::Vec;

use mago_allocator::arena::LocalArena;
use mago_allocator::iter::*;

#[test]
fn collect_in_vec() {
    let arena = LocalArena::new();
    let collected: Vec<'_, i32, LocalArena> = (0..5).collect_in(&arena);

    assert_eq!(collected.as_slice(), &[0, 1, 2, 3, 4]);
}

#[test]
fn collect_in_hashset_deduplicates() {
    let arena = LocalArena::new();
    let collected: HashSet<'_, i32, LocalArena> = [1, 2, 2, 3].into_iter().collect_in(&arena);

    assert_eq!(collected.len(), 3);
    assert!(collected.contains(&2));
}

#[test]
fn collect_in_hashmap() {
    let arena = LocalArena::new();
    let collected: HashMap<'_, i32, i32, LocalArena> = [(1, 10), (2, 20)].into_iter().collect_in(&arena);

    assert_eq!(collected.get(&2), Some(&20));
}
