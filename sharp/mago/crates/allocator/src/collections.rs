/// The hash builder of the arena-backed hash collections, one seed on every run.
pub use mago_hash::FixedState;

/// A hash map whose entries live in an arena.
///
/// The allocator slot is fixed to `&'arena A`, so construct it with
/// [`hashbrown::HashMap::with_hasher_in`] (or `with_capacity_and_hasher_in`) and pass `&arena`:
///
/// ```ignore
/// let mut map: HashMap<u32, u32, SharedArena> = HashMap::with_hasher_in(FixedState::default(), &arena);
/// ```
pub type HashMap<'arena, K, V, A, S = FixedState> = hashbrown::HashMap<K, V, S, &'arena A>;

/// A hash set whose elements live in an arena. See [`HashMap`] for construction.
pub type HashSet<'arena, T, A, S = FixedState> = hashbrown::HashSet<T, S, &'arena A>;

/// A low-level hash table whose entries live in an arena. See [`HashMap`] for construction.
pub type HashTable<'arena, T, A> = hashbrown::HashTable<T, &'arena A>;
