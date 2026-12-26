//! The index of a save's rows, in layers, as Git keeps its split commit-graph.
//!
//! A save writes one layer of the rows it changed, and a reader asks the newest layer first.
//!
//! A row is found by binary search, so a save reads the rows it asks for and no other. It holds a file or a folder with
//! its status and hash, or a declaration with its file and the files that use it.

use std::collections::BTreeMap;

use mago_database::loader::Status;

/// How many layers an index holds before a build joins them into one, as Git's auto gc does at 50 packs.
const MOST_LAYERS: usize = 50;

/// A layer's rows, sorted by key, as one blob.
///
/// It holds the number of rows, where each row starts, then each row as the length of its key, the key, the length of
/// its value and the value. A row that removes its key has [`REMOVED`] as its value's length. Every number is a
/// little-endian `u32`.
#[derive(Debug)]
pub struct Layer(Vec<u8>);

/// The value length of a row that removes its key.
const REMOVED: u32 = u32::MAX;

impl Layer {
    /// The layer of `rows`, each a key with its value, or with none where the layer removes the key.
    #[must_use]
    #[allow(clippy::little_endian_bytes)]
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
        let mut end = 4usize.checked_add(count.checked_mul(4)?)?;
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

    #[allow(clippy::little_endian_bytes)]
    fn number(&self, at: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(4)?)?;

        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    }

    /// The layer as a store holds it: its length, then its blob.
    #[must_use]
    pub fn frame(&self) -> Vec<u8> {
        [&number(self.0.len())[..], &self.0].concat()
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

    /// Where the first row whose key is `key` or past it stands.
    fn first_from(&self, key: &[u8]) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.row(middle).is_some_and(|(held, _)| held < key) {
                low = middle + 1;
            } else {
                high = middle;
            }
        }

        low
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

/// A file or a folder as the last build saw it: its row's value, under [`Stamp::key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp<'row> {
    /// Its size, modification time, inode and device, which a build compares the disk with.
    pub status: Status,
    /// The hash of a file's text, or all zero for a folder.
    pub hash: [u8; 16],
    /// The path a linked file's text is at, or none for a file that is no link.
    pub real: Option<&'row [u8]>,
}

impl<'row> Stamp<'row> {
    const PREFIX: &'static [u8] = b"f";

    /// The key of the row of the file or folder at `path`.
    #[must_use]
    pub fn key(path: &[u8]) -> Vec<u8> {
        [Self::PREFIX, path].concat()
    }

    #[must_use]
    #[allow(clippy::little_endian_bytes)]
    pub fn value(&self) -> Vec<u8> {
        let Status(size, modified, inode, device) = self.status;

        [
            &size.to_le_bytes()[..],
            &modified.to_le_bytes(),
            &inode.to_le_bytes(),
            &device.to_le_bytes(),
            &self.hash,
            self.real.unwrap_or_default(),
        ]
        .concat()
    }

    #[allow(clippy::little_endian_bytes)]
    fn read(value: &'row [u8]) -> Option<Self> {
        let (size, value) = value.split_first_chunk()?;
        let (modified, value) = value.split_first_chunk()?;
        let (inode, value) = value.split_first_chunk()?;
        let (device, value) = value.split_first_chunk()?;
        let status = Status(
            u64::from_le_bytes(*size),
            i64::from_le_bytes(*modified),
            u64::from_le_bytes(*inode),
            u64::from_le_bytes(*device),
        );

        let (hash, real) = value.split_first_chunk()?;

        Some(Self { status, hash: *hash, real: (!real.is_empty()).then_some(real) })
    }
}

/// Who uses a declaration: its row's value, under [`Uses::key`].
#[derive(Debug, PartialEq, Eq)]
pub struct Uses<'row> {
    /// The path of the file that declares it.
    pub file: &'row [u8],
    /// The path of each file that uses it.
    pub users: Vec<&'row [u8]>,
}

impl<'row> Uses<'row> {
    /// The key of the row of the declaration `name`, which PHP reads in any case.
    #[must_use]
    pub fn key(name: &[u8]) -> Vec<u8> {
        [&b"d"[..], &name.to_ascii_lowercase()].concat()
    }

    /// Each path as its length and its bytes, the declaring file first.
    #[must_use]
    pub fn value(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for path in std::iter::once(&self.file).chain(&self.users) {
            bytes.extend(number(path.len()));
            bytes.extend_from_slice(path);
        }

        bytes
    }

    #[allow(clippy::little_endian_bytes)]
    fn read(mut value: &'row [u8]) -> Option<Self> {
        let mut paths = Vec::new();
        while !value.is_empty() {
            let (length, rest) = value.split_first_chunk()?;
            let (path, rest) = rest.split_at_checked(usize::try_from(u32::from_le_bytes(*length)).ok()?)?;
            paths.push(path);
            value = rest;
        }
        let mut paths = paths.into_iter();

        Some(Self { file: paths.next()?, users: paths.collect() })
    }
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

    /// The index of the layers the store `bytes` hold whole, with the length of those layers. A layer a stopped build
    /// wrote a part of, and whatever follows it, is left out.
    #[must_use]
    #[allow(clippy::little_endian_bytes)]
    pub fn read(bytes: &[u8]) -> (Self, usize) {
        let mut layers = Vec::new();
        let mut rest = bytes;
        while let Some((length, after)) = rest.split_first_chunk()
            && let Some((blob, after)) =
                usize::try_from(u32::from_le_bytes(*length)).ok().and_then(|length| after.split_at_checked(length))
            && let Some(layer) = Layer::read(blob.to_vec())
        {
            layers.push(layer);
            rest = after;
        }

        (Self { layers }, bytes.len() - rest.len())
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

    /// Each file and folder the index holds, by its path: what a save compares the disk with, so it walks nothing.
    #[must_use]
    pub fn stamps(&self) -> BTreeMap<&[u8], Stamp<'_>> {
        let mut rows: BTreeMap<&[u8], Option<&[u8]>> = BTreeMap::new();
        for layer in &self.layers {
            rows.extend(
                (layer.first_from(Stamp::PREFIX)..layer.len())
                    .map_while(|at| layer.row(at).filter(|(key, _)| key.starts_with(Stamp::PREFIX))),
            );
        }

        rows.into_iter()
            .filter_map(|(key, value)| Some((key.strip_prefix(Stamp::PREFIX)?, Stamp::read(value?)?)))
            .collect()
    }

    /// Who uses the declaration `name`, or none when no row holds it.
    #[must_use]
    pub fn uses(&self, name: &[u8]) -> Option<Uses<'_>> {
        Uses::read(self.get(&Uses::key(name))?)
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
