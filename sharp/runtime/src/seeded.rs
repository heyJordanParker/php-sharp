//! The hashes of keys, which a seed of the process changes, so nobody who picks the keys knows which ones collide.
//! wasm/seeded.rs takes this one's place in a module.

use std::hash::BuildHasher;
use std::sync::LazyLock;

pub(crate) use foldhash::fast::RandomState;
pub(crate) use std::collections::HashMap;
pub(crate) use std::collections::HashSet;

/// What hashes a `string` key: a long one the hasher, and a short one the three seeds. They are made once for the
/// process.
static TEXTS: LazyLock<(RandomState, [u64; 3])> = LazyLock::new(|| {
    let hasher = RandomState::default();
    let seeds = [1u64, 2, 3].map(|seed| hasher.hash_one(seed) | 1);

    (hasher, seeds)
});

/// See [`TEXTS`].
#[inline(always)]
pub(crate) fn texts() -> (&'static RandomState, [u64; 3]) {
    let (hasher, seeds) = &*TEXTS;

    (hasher, *seeds)
}
