//! An interner's entries made while the program is built, which a run takes as they are, without hashing, comparing or
//! copying one of them.
//!
//! An image holds the entries of a list of words and a table to find them by, each at its offset in the image, so it
//! holds no address a loader has to fill in, and a run reads from the program's file the pages of the words it uses.
//!
//! ```text
//! | count: u32 | slots: u32 | offset: [u32; count] | (offset: u32, tag: u32) [slots] | pad | entries |
//! ```

use std::cell::UnsafeCell;
use std::ptr::NonNull;
use std::sync::Arc;

use crate::Word;
use crate::interner;
use crate::interner::ENTRY_BYTES;
use crate::interner::Entry;

/// How many bytes stand before the offsets: the count of the words and that of the slots.
const HEADER: usize = 8;

/// The bytes [`encode`] gave, in memory an entry's link to its lowercase form can be written in.
#[repr(C, align(8))]
pub struct ImageBytes<const SIZE: usize>(UnsafeCell<[u8; SIZE]>);

// SAFETY: every byte but the links is only read, and a link is read and written as an atomic alone.
unsafe impl<const SIZE: usize> Sync for ImageBytes<SIZE> {}

impl<const SIZE: usize> ImageBytes<SIZE> {
    #[must_use]
    pub const fn new(bytes: [u8; SIZE]) -> Self {
        Self(UnsafeCell::new(bytes))
    }

    /// The image the bytes hold.
    #[must_use]
    pub const fn image(&'static self) -> Image {
        Image { start: self.0.get().cast(), size: SIZE }
    }
}

/// The words of an [`ImageBytes`].
#[derive(Debug, Clone, Copy)]
pub struct Image {
    start: *const u8,
    size: usize,
}

// SAFETY: as for `ImageBytes`, which an image points into for the whole run.
unsafe impl Send for Image {}
// SAFETY: as above.
unsafe impl Sync for Image {}

/// The bytes of the image of `words`, which are distinct.
///
/// # Panics
///
/// Panics when the image would take 4 GiB.
#[must_use]
#[allow(clippy::expect_used, reason = "no build makes an image of 4 GiB")]
pub fn encode(words: &[Word]) -> Vec<u8> {
    let small = |number: usize| u32::try_from(number).expect("an image is smaller than 4 GiB");
    let slots = (words.len() * 2).next_power_of_two();
    let entries = (HEADER + words.len() * 4 + slots * 8).next_multiple_of(align_of::<Entry>());
    let mut bytes = Vec::with_capacity(entries);
    bytes.extend(small(words.len()).to_le_bytes());
    bytes.extend(small(slots).to_le_bytes());
    bytes.resize(entries, 0);
    for (index, word) in words.iter().enumerate() {
        let hash = interner::hash(word.as_bytes());
        let offset = small(bytes.len()).to_le_bytes();
        bytes[HEADER + index * 4..][..4].copy_from_slice(&offset);
        let mut pos = first_slot(hash, slots);
        let mut probe = 0;
        while bytes[HEADER + words.len() * 4 + pos * 8..][..4] != [0; 4] {
            probe += 1;
            pos = (pos + probe) & (slots - 1);
        }
        let slot = &mut bytes[HEADER + words.len() * 4 + pos * 8..][..8];
        slot[..4].copy_from_slice(&offset);
        slot[4..].copy_from_slice(&tag(hash).to_le_bytes());
        bytes.extend(interner::encode_entry(word.as_bytes(), hash));
        bytes.resize(bytes.len().next_multiple_of(align_of::<Entry>()), 0);
    }

    bytes
}

/// The slot a search for a word of `hash` starts at, of `slots`, a power of two.
fn first_slot(hash: u64, slots: usize) -> usize {
    (hash as usize) & (slots - 1)
}

/// The bits of `hash` a slot holds, so a search reads the entry of another word rarely.
fn tag(hash: u64) -> u32 {
    (hash >> 32) as u32
}

impl Image {
    /// Has the interner start with this image's words, and says whether it did. It does only in a process that interned
    /// nothing yet, since each word has one entry, and where the program hashes as the build that made the image.
    pub fn install(self) -> bool {
        interner::start_with(self)
    }

    /// The first `count` words of the image, in the order they were given in. They are interned each where the interner
    /// did not start with the image.
    ///
    /// # Panics
    ///
    /// Panics when the image holds fewer words.
    #[must_use]
    pub fn words(self, count: usize) -> Arc<[Word]> {
        assert!(count <= self.count(), "an image holds the words its build gave it");
        let installed = self.install();
        let word = |index| {
            let entry = self.entry(self.number(HEADER + index * 4));
            if installed { Word::of_entry(entry) } else { Word::new(self.entry_bytes(entry)) }
        };

        (0..count).map(word).collect()
    }

    /// The entry of the word with `bytes`, which hash to `hash`, when the image holds it.
    pub(crate) fn find(self, bytes: &[u8], hash: u64) -> Option<NonNull<Entry>> {
        let count = self.count();
        let slots = self.number(4) as usize;
        let mut pos = first_slot(hash, slots);
        let mut probe = 0;
        loop {
            let slot = HEADER + count * 4 + pos * 8;
            let offset = self.number(slot);
            if offset == 0 {
                return None;
            }
            if self.number(slot + 4) == tag(hash) {
                let entry = self.entry(offset);
                if self.entry_bytes(entry) == bytes {
                    return Some(entry);
                }
            }
            probe += 1;
            pos = (pos + probe) & (slots - 1);
        }
    }

    /// Whether the interner of this program gives the image's first word the hash its entry holds.
    pub(crate) fn hashes_alike(self) -> bool {
        self.count() > 0 && {
            let entry = self.entry(self.number(HEADER));
            // SAFETY: `entry` is an entry of the image.
            unsafe { (*entry.as_ptr()).hash == interner::hash(self.entry_bytes(entry)) }
        }
    }

    pub(crate) fn is(self, other: Image) -> bool {
        self.start == other.start
    }

    fn count(self) -> usize {
        self.number(0) as usize
    }

    /// The number at the offset `at`, which is a multiple of four.
    fn number(self, at: usize) -> u32 {
        debug_assert!(at + 4 <= self.size && at.is_multiple_of(4));
        // SAFETY: `encode` gave the image, whose counts and offsets stay within it, and nothing writes a number.
        u32::from_le(unsafe { self.start.add(at).cast::<u32>().read() })
    }

    /// The entry at `offset`, one of the image's own.
    fn entry(self, offset: u32) -> NonNull<Entry> {
        debug_assert!(offset as usize + ENTRY_BYTES <= self.size);
        // SAFETY: `encode` put an entry there, aligned as one in an image aligned as one. The bytes are an `UnsafeCell`'s.
        unsafe { NonNull::new_unchecked(self.start.add(offset as usize).cast::<Entry>().cast_mut()) }
    }

    fn entry_bytes(self, entry: NonNull<Entry>) -> &'static [u8] {
        // SAFETY: `entry` is an entry of the image, which lives for the whole run.
        unsafe { Entry::bytes(entry.as_ptr()) }
    }
}
