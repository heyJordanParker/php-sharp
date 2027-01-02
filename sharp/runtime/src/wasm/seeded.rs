//! The hashes of keys in a module. A module's memory is the same at each start, and foldhash and std take their seeds
//! from addresses, so each program would hash as every other does. These seeds are random bytes of the host.

use std::cell::Cell;
use std::hash::BuildHasher;
use std::hash::Hasher;

use crate::value::folded;

pub(crate) type HashMap<Key, Value, State = RandomState> = std::collections::HashMap<Key, Value, State>;
pub(crate) type HashSet<Key, State = RandomState> = std::collections::HashSet<Key, State>;

thread_local! {
    /// None of them is 0 once they were made.
    static SEEDS: Cell<[u64; 3]> = const { Cell::new([0; 3]) };
}

fn seeds() -> [u64; 3] {
    let seeds = SEEDS.get();
    if seeds[0] != 0 {
        return seeds;
    }
    let mut bytes = [0; 24];
    // SAFETY: the host fills the bytes before the call returns.
    unsafe { crate::wasm::host::random(bytes.as_mut_ptr(), bytes.len()) };
    // SAFETY: both are 24 bytes, and any bits are an int's.
    let seeds = unsafe { std::mem::transmute::<[u8; 24], [u64; 3]>(bytes) }.map(|word| word | 1);
    SEEDS.set(seeds);

    seeds
}

/// What hashes a `string` key: a long one the hasher, and a short one the three seeds.
pub(crate) fn texts() -> (RandomState, [u64; 3]) {
    (RandomState, seeds())
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RandomState;

impl BuildHasher for RandomState {
    type Hasher = Seeded;

    fn build_hasher(&self) -> Seeded {
        let seeds = seeds();

        Seeded { seeds, hash: seeds[2] }
    }
}

/// Folds each 16 bytes into the hash of those before them.
pub(crate) struct Seeded {
    seeds: [u64; 3],
    hash: u64,
}

impl Seeded {
    fn take(&mut self, low: u64, high: u64) {
        self.hash = folded(low ^ self.hash, high ^ self.seeds[1]);
    }
}

impl Hasher for Seeded {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(16) {
            let mut words = [0; 16];
            words[..part.len()].copy_from_slice(part);
            // SAFETY: both are 16 bytes, and any bits are an int's.
            let [low, high] = unsafe { std::mem::transmute::<[u8; 16], [u64; 2]>(words) };
            self.take(low, high);
        }
        self.take(bytes.len() as u64, self.seeds[0]);
    }

    fn write_u8(&mut self, value: u8) {
        self.write_u64(u64::from(value));
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.take(value, self.seeds[0]);
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn finish(&self) -> u64 {
        folded(self.hash, self.seeds[0])
    }
}
