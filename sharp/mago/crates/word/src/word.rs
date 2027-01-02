use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::Hash;
use std::hash::Hasher;

use std::ptr::NonNull;

use crate::interner::Entry;
use crate::interner::intern;
use crate::interner::lowercase;

/// A globally-interned, byte-string handle.
///
/// `Word` is `Copy` and cheap to compare and hash — equality is bitwise, hashing is
/// of the canonical bit pattern, and two `Word`s with the same content are guaranteed
/// to have identical bits.
///
/// # Storage
///
/// Every `Word` is a pointer to its bytes in the interner's leaked global arena, the size of a `NonNull`. The pointer
/// is canonical: two `Word`s with the same content hold the same pointer.
#[derive(Copy, Clone)]
#[repr(C)]
pub struct Word {
    repr: Repr,
}

#[derive(Copy, Clone)]
#[repr(transparent)]
struct Repr {
    ptr: NonNull<Entry>,
}

// SAFETY: arena memory is never freed, never mutated, and is reachable from any thread.
unsafe impl Send for Word {}
// SAFETY: same as `Send`: the interned bytes are immutable and live for the program's
// lifetime, so concurrent reads are safe.
unsafe impl Sync for Word {}

impl Word {
    /// Interns `bytes` and returns its canonical [`Word`].
    #[inline]
    #[must_use]
    pub fn new(bytes: &[u8]) -> Word {
        Word::from_bytes(bytes)
    }

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Word {
        Word { repr: Repr { ptr: intern(bytes) } }
    }

    /// The word whose entry is `entry`, its bytes' only one.
    #[inline]
    pub(crate) fn of_entry(entry: NonNull<Entry>) -> Word {
        Word { repr: Repr { ptr: entry } }
    }

    /// Returns the byte content of this `Word`.
    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: `repr.ptr` is the NonNull written at construction; the entry it points to
        // lives for the lifetime of the process.
        unsafe { Entry::bytes(self.repr.ptr.as_ptr()) }
    }

    /// Returns the `Word` of this one's ASCII lowercase form. The interner links each word it holds to that form the
    /// first time it is asked, so later calls neither lowercase nor intern.
    #[inline]
    #[must_use]
    pub fn to_ascii_lowercase(self) -> Word {
        Word { repr: Repr { ptr: lowercase(self.repr.ptr) } }
    }

    /// Returns the length, in bytes, of this `Word`.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        // SAFETY: see `as_bytes` — `repr.ptr` is the canonical interner pointer.
        unsafe { self.repr.ptr.as_ref().len as usize }
    }

    /// Returns `true` if this `Word` has zero length.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the bytes interpreted as UTF-8 if they are valid; otherwise `None`.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(self.as_bytes()).ok()
    }

    /// Returns the bytes as UTF-8, replacing invalid sequences with the replacement
    /// character (`U+FFFD`).
    #[inline]
    #[must_use]
    pub fn as_str_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(self.as_bytes())
    }
}

impl PartialEq for Word {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.repr.ptr == other.repr.ptr
    }
}

impl Eq for Word {}

impl Hash for Word {
    #[inline]
    fn hash<H>(&self, state: &mut H)
    where
        H: Hasher,
    {
        // Hash the interner entry's precomputed content hash, never the pointer: the pointer
        // value varies between processes, which would make any `WordMap`/`WordSet` iteration
        // order non-deterministic across runs.
        // SAFETY: `repr.ptr` is the canonical interner pointer written at construction; the
        // `Entry` it addresses lives for the lifetime of the process.
        state.write_u64(unsafe { self.repr.ptr.as_ref().hash });
    }
}

impl PartialOrd for Word {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Word {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        // Names in order share their first words, and a word's bytes stand in one place.
        if self == other { Ordering::Equal } else { self.as_bytes().cmp(other.as_bytes()) }
    }
}

impl fmt::Debug for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.as_str() {
            Some(s) => fmt::Debug::fmt(s, f),
            None => fmt::Debug::fmt(self.as_bytes(), f),
        }
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        mago_bytes::write_escaped(f, self.as_bytes())
    }
}

impl From<&[u8]> for Word {
    #[inline]
    fn from(bytes: &[u8]) -> Word {
        Word::new(bytes)
    }
}

impl From<&str> for Word {
    #[inline]
    fn from(s: &str) -> Word {
        Word::new(s.as_bytes())
    }
}

impl AsRef<[u8]> for Word {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

/// The table a `Word` serializes through on this thread, while [`Word::with_indexes`] or [`Word::with_table`] runs.
#[cfg(feature = "serde")]
enum Table {
    /// Each `Word` serializes as its index among the distinct words met so far, in the order first met.
    Written { indexes: mago_hash::HashMap<Word, usize>, words: Vec<Word> },
    /// Each `Word` deserializes from its index among these words.
    Read(std::sync::Arc<[Word]>),
}

#[cfg(feature = "serde")]
std::thread_local! {
    static TABLE: std::cell::RefCell<Option<Table>> = const { std::cell::RefCell::new(None) };
}

/// Puts back the table the thread had before, when the closure it serves returns or unwinds, so a decode that runs
/// inside an encode, or inside another decode, leaves that one's table in place.
#[cfg(feature = "serde")]
struct Installed {
    previous: Option<Option<Table>>,
}

#[cfg(feature = "serde")]
impl Installed {
    fn new(table: Option<Table>) -> Installed {
        let previous = TABLE.with_borrow_mut(|installed| std::mem::replace(installed, table));

        Installed { previous: Some(previous) }
    }

    fn take(mut self) -> Option<Table> {
        let previous = self.previous.take().flatten();

        TABLE.with_borrow_mut(|installed| std::mem::replace(installed, previous))
    }
}

#[cfg(feature = "serde")]
impl Drop for Installed {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            TABLE.with_borrow_mut(|installed| *installed = previous);
        }
    }
}

/// The index of `word` in `words`, which takes it when it is new.
#[cfg(feature = "serde")]
fn index_of(word: Word, indexes: &mut mago_hash::HashMap<Word, usize>, words: &mut Vec<Word>) -> usize {
    *indexes.entry(word).or_insert_with(|| {
        words.push(word);
        words.len() - 1
    })
}

#[cfg(feature = "serde")]
impl Word {
    /// Runs `encode`, in which each `Word` serializes as its index in a table of the distinct words it met, in the
    /// order first met, and returns what `encode` returned with that table. [`Word::with_table`] reads it back.
    pub fn with_indexes<T>(encode: impl FnOnce() -> T) -> (T, Vec<Word>) {
        let installed =
            Installed::new(Some(Table::Written { indexes: mago_hash::HashMap::default(), words: Vec::new() }));
        let value = encode();
        let words = match installed.take() {
            Some(Table::Written { words, .. }) => words,
            _ => Vec::new(),
        };

        (value, words)
    }

    /// Runs `encode` with what gives each word its index in the table this thread encodes with, or nothing when it
    /// encodes with none.
    pub fn indexing<T>(encode: impl FnOnce(&mut dyn FnMut(Word) -> usize) -> T) -> Option<T> {
        TABLE.with_borrow_mut(|table| match table {
            Some(Table::Written { indexes, words }) => Some(encode(&mut |word| index_of(word, indexes, words))),
            _ => None,
        })
    }

    /// Runs `decode`, in which each `Word` deserializes from its index in `words`, the table
    /// [`Word::with_indexes`] gave.
    pub fn with_table<T>(words: impl Into<std::sync::Arc<[Word]>>, decode: impl FnOnce() -> T) -> T {
        let installed = Installed::new(Some(Table::Read(words.into())));
        let value = decode();
        drop(installed);

        value
    }

    /// Runs `decode`, in which each `Word` deserializes from its bytes, as no table was installed, and leaves the
    /// thread's table as it was.
    pub fn without_table<T>(decode: impl FnOnce() -> T) -> T {
        let installed = Installed::new(None);
        let value = decode();
        drop(installed);

        value
    }

    /// The table [`Word::with_table`] installed on this thread, which a later decode of what was read under it reads
    /// again, or none when no table is installed or the thread is encoding.
    #[must_use]
    pub fn current_table() -> Option<std::sync::Arc<[Word]>> {
        TABLE.with_borrow(|installed| match installed {
            Some(Table::Read(words)) => Some(std::sync::Arc::clone(words)),
            _ => None,
        })
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Word {
    #[inline]
    fn serialize<S>(&self, ser: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let index = TABLE.with_borrow_mut(|table| match table {
            Some(Table::Written { indexes, words }) => Some(index_of(*self, indexes, words)),
            _ => None,
        });
        match index {
            Some(index) => ser.serialize_u64(index as u64),
            None => ser.serialize_bytes(self.as_bytes()),
        }
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Word {
    fn deserialize<D>(de: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if TABLE.with_borrow(|table| matches!(table, Some(Table::Read(_)))) {
            let index = <u64 as serde::Deserialize>::deserialize(de)?;

            return TABLE
                .with_borrow(|table| match table {
                    Some(Table::Read(words)) => usize::try_from(index).ok().and_then(|index| words.get(index).copied()),
                    _ => None,
                })
                .ok_or_else(|| serde::de::Error::custom("a word's index is outside its part's table"));
        }

        struct V;

        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Word;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a byte sequence")
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(Word::new(v))
            }

            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(Word::new(&v))
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(Word::new(v.as_bytes()))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(Word::new(v.as_bytes()))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut out: Vec<u8> = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(b) = seq.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(Word::new(&out))
            }
        }

        de.deserialize_bytes(V)
    }
}
