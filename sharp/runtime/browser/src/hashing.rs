//! What hashes the keys of the runtime's tables, as sharp/runtime's `hashing` does. A page's keys are its own, so they
//! need no seed, and a few steps for each word keep the page's code small.

use std::hash::BuildHasher;
use std::hash::Hasher;

/// A table of the runtime's own.
pub type HashMap<K, V> = hashbrown::HashMap<K, V, State>;

#[derive(Debug, Clone, Copy, Default)]
pub struct State;

impl BuildHasher for State {
    type Hasher = Words;

    fn build_hasher(&self) -> Words {
        Words(0)
    }
}

/// The hash of the words written so far, as Firefox hashes the names its parser reads.
#[derive(Debug)]
pub struct Words(u64);

impl Hasher for Words {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            self.write_u64(part.iter().fold(0, |word, &byte| word << 8 | u64::from(byte)));
        }
    }

    fn write_u8(&mut self, word: u8) {
        self.write_u64(word.into());
    }

    fn write_u32(&mut self, word: u32) {
        self.write_u64(word.into());
    }

    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517C_C1B7_2722_0A95);
    }

    fn write_usize(&mut self, word: usize) {
        self.write_u64(word as u64);
    }

    fn finish(&self) -> u64 {
        // A table picks a place by the low bits, which a product mixes least.
        self.0 ^ self.0 >> 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_differ_little_take_places_of_their_own() {
        let hashes: std::collections::BTreeSet<u64> =
            (0..1000_u32).map(|key| State.hash_one(format!("row {key}")) % 4096).collect();

        assert!(hashes.len() > 800, "{}", hashes.len());
    }
}
