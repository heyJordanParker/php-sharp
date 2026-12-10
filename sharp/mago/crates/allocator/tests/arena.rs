use mago_allocator::arena::*;
use mago_allocator::collections::FixedState;
use mago_allocator::collections::HashMap;
use mago_allocator::vec::Vec;

#[test]
fn local_alloc_roundtrips() {
    let arena = LocalArena::new();
    let value = arena.alloc(42u32);

    assert_eq!(*value, 42);
}

#[test]
fn alloc_str_copies() {
    let arena = LocalArena::new();
    let copied = arena.alloc_str("hello");

    assert_eq!(copied, "hello");
}

#[test]
fn alloc_fmt_formats_into_arena() {
    let arena = LocalArena::new();
    let formatted = arena.alloc_fmt(format_args!("{}+{}={}", 2, 3, 5));

    assert_eq!(formatted, "2+3=5");
}

#[test]
fn format_in_macro_formats_into_arena() {
    let arena = LocalArena::new();
    let label = mago_allocator::format_in!(arena, "{}::{}", "App", "VERSION");

    assert_eq!(label, "App::VERSION");
}

#[test]
fn alloc_slice_copy_copies() {
    let arena = LocalArena::new();
    let slice = arena.alloc_slice_copy(&[1, 2, 3]);

    assert_eq!(slice, &[1, 2, 3]);
}

#[test]
fn alloc_slice_fill_with_invokes_closure() {
    let arena = LocalArena::new();
    let slice = arena.alloc_slice_fill_with(4, |index| index * 2);

    assert_eq!(slice, &[0, 2, 4, 6]);
}

#[test]
fn shared_vec_grows_in_place() {
    let arena = SharedArena::new();
    let mut vec = Vec::new_in(&arena);
    for value in 0..1000 {
        vec.push(value);
    }

    assert_eq!(vec.len(), 1000);
    assert_eq!(vec.last(), Some(&999));
}

#[test]
fn scoped_alloc_roundtrips() {
    let shared = SharedArena::new();
    let scoped = shared.scoped();
    let value = scoped.alloc(7u8);

    assert_eq!(*value, 7);
}

#[test]
fn arena_hashmap_roundtrips() {
    let arena = SharedArena::new();
    let mut map = HashMap::with_hasher_in(FixedState::default(), &arena);
    map.insert(1u32, "one");

    assert_eq!(map.get(&1), Some(&"one"));
}

#[cfg(feature = "serde")]
#[test]
fn arena_vec_serializes() {
    let arena = LocalArena::new();
    let mut numbers = Vec::new_in(&arena);
    numbers.extend([1, 2, 3]);

    let json = serde_json::to_string(&numbers);

    assert!(matches!(json.as_deref(), Ok("[1,2,3]")));
}
