//! What hashes the keys of the runtime's tables: seeded for each process, so no one who sends keys can have them
//! collide.

/// A table of the runtime's own.
pub type HashMap<K, V> = hashbrown::HashMap<K, V, State>;

pub type State = foldhash::fast::RandomState;
