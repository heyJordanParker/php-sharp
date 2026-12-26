//! The index of a save's rows, in layers, as Git keeps its split commit-graph.
//!
//! A save writes one layer of the rows it changed, and a reader asks the newest layer first. A row is found by binary
//! search, so a save reads the rows it asks for and no other.

use std::collections::BTreeMap;

/// How many layers an index holds before a build joins them into one, as Git's auto gc does at 50 packs.
const MOST_LAYERS: usize = 50;

/// A layer's rows, sorted by key, as one blob: the number of rows, where each row starts, then each row as the length of
/// its key, the key, the length of its value and the value. A row that removes its key has [`REMOVED`] as its value's
/// length. Every number is a little-endian `u32`.
#[derive(Debug)]
pub struct Layer(Vec<u8>);

/// The value length of a row that removes its key.
const REMOVED: u32 = u32::MAX;

impl Layer {
    /// The layer of `rows`, each a key with its value, or with none where the layer removes the key.
    #[must_use]
    pub fn of(rows: &BTreeMap<&[u8], Option<&[u8]>>) -> Self {
        let mut bytes = number(rows.len()).to_vec();
        let mut at = 4 + 4 * rows.len();
        for (key, value) in rows {
            bytes.extend(number(at));
            at += 8 + key.len() + value.map_or(0, <[u8]>::len);
        }
        for (key, value) in rows {
            bytes.extend(number(key.len()));
            bytes.extend_from_slice(key);
            bytes.extend(value.map_or(REMOVED.to_le_bytes(), |value| number(value.len())));
            bytes.extend_from_slice(value.unwrap_or_default());
        }

        Self(bytes)
    }

    /// The layer `bytes` hold, or none when they hold no whole layer.
    #[must_use]
    pub fn read(bytes: Vec<u8>) -> Option<Self> {
        let layer = Self(bytes);
        let count = layer.number(0)?;
        let mut end = 4_usize.checked_add(count.checked_mul(4)?)?;
        for at in 0..count {
            if layer.number(4 + 4 * at)? != end {
                return None;
            }
            let (key, value) = layer.row(at)?;
            end += 8 + key.len() + value.map_or(0, <[u8]>::len);
        }

        (end == layer.0.len()).then_some(layer)
    }

    /// The blob that holds the layer.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    fn number(&self, at: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(4)?)?;

        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    }

    /// The number of rows.
    fn len(&self) -> usize {
        self.number(0).unwrap_or(0)
    }

    /// The key and value of the row at `at`, in key order.
    fn row(&self, at: usize) -> Option<(&[u8], Option<&[u8]>)> {
        let start = self.number(4 + 4 * at)?;
        let key_start = start.checked_add(4)?;
        let key_end = key_start.checked_add(self.number(start)?)?;
        let key = self.0.get(key_start..key_end)?;
        let value_start = key_end.checked_add(4)?;
        let length = self.number(key_end)?;
        let value = if u32::try_from(length).ok()? == REMOVED {
            None
        } else {
            Some(self.0.get(value_start..value_start.checked_add(length)?)?)
        };

        Some((key, value))
    }

    /// The value of `key`'s row, none inside where the layer removes the key, or none when it holds no row of it.
    fn find(&self, key: &[u8]) -> Option<Option<&[u8]>> {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            let (held, value) = self.row(middle)?;
            match held.cmp(key) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(value),
            }
        }

        None
    }
}

/// `length` as a layer writes it. A layer holds one save's rows or a project's, far below 4 GiB.
#[allow(clippy::expect_used, clippy::little_endian_bytes)]
fn number(length: usize) -> [u8; 4] {
    u32::try_from(length).expect("a layer of the index is below 4 GiB").to_le_bytes()
}

/// The layers of an index, oldest first.
#[derive(Debug, Default)]
pub struct Index {
    layers: Vec<Layer>,
}

impl Index {
    /// The index of `layers`, oldest first.
    #[must_use]
    pub fn new(layers: Vec<Layer>) -> Self {
        Self { layers }
    }

    /// The layers, oldest first, as a store keeps them.
    #[must_use]
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// The value of `key` in the newest layer that holds a row of it, or none when that row removes the key or no layer
    /// holds one.
    #[must_use]
    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        self.layers.iter().rev().find_map(|layer| layer.find(key)).flatten()
    }

    /// Adds `layer` as the newest one, and joins every layer into one once the index holds more than [`MOST_LAYERS`].
    pub fn push(&mut self, layer: Layer) {
        self.layers.push(layer);
        if self.layers.len() <= MOST_LAYERS {
            return;
        }

        let mut rows: BTreeMap<&[u8], Option<&[u8]>> = BTreeMap::new();
        for layer in &self.layers {
            rows.extend((0..layer.len()).filter_map(|at| layer.row(at)));
        }
        // No layer is left below the joined one, so a removed key has nothing to hide.
        rows.retain(|_, value| value.is_some());
        let joined = Layer::of(&rows);
        self.layers = vec![joined];
    }
}
