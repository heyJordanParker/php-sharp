//! Encodings that write each distinct [`Word`] once.
//!
//! A [`WordTable`] maps each word's key, the `xxh3_64` hash of its bytes, to the word. While one of its encodes runs on
//! a thread, every [`Word`] serializes as its key and joins the table; while one of its decodes runs, every [`Word`]
//! deserializes its key as a lookup in the table, whose words were each interned once when the table was read. Outside
//! both, a [`Word`] serializes as its bytes, so every other serializer reads and writes its text.
//!
//! A key depends on its word alone, never on the order words are met, so a value encodes to the same bytes through any
//! table, and two tables merge by their keys.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::sync::Arc;

use bincode::config::standard;
use bincode::error::DecodeError;
use bincode::error::EncodeError;
use foldhash::fast::FixedState;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use xxhash_rust::xxh3::xxh3_64;

use crate::Word;

type Words = HashMap<u64, Word, FixedState>;

thread_local! {
    /// The words of the encode that runs on this thread, if one does.
    static ENCODING: RefCell<Option<Words>> = const { RefCell::new(None) };
    /// The words of the decode that runs on this thread, if one does.
    static DECODING: RefCell<Option<Arc<Words>>> = const { RefCell::new(None) };
}

/// Each word an encoding wrote, by its key.
#[derive(Clone, Debug, Default)]
pub struct WordTable {
    words: Arc<Words>,
}

impl WordTable {
    /// The bincode bytes of `value`, each word of it written as its key, which this table gains.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError`] when `value` does not encode, or two of the words it and this table hold share a key,
    /// which the error names.
    pub fn encode<T>(&mut self, value: &T) -> Result<Vec<u8>, EncodeError>
    where
        T: Serialize + ?Sized,
    {
        let words = std::mem::take(Arc::make_mut(&mut self.words));
        let outer = ENCODING.replace(Some(words));
        let encoded = bincode::serde::encode_to_vec(value, standard());
        *Arc::make_mut(&mut self.words) = ENCODING.replace(outer).unwrap_or_default();

        encoded
    }

    /// The value `bytes` hold, each of its words read through this table, which [`Self::encode`] wrote them into.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] when `bytes` hold no such value, or name a key this table doesn't hold.
    pub fn decode<T>(&self, bytes: &[u8]) -> Result<T, DecodeError>
    where
        T: DeserializeOwned,
    {
        let outer = DECODING.replace(Some(Arc::clone(&self.words)));
        let decoded = bincode::serde::decode_from_slice(bytes, standard());
        DECODING.set(outer);

        decoded.map(|(value, _)| value)
    }

    /// Moves every word of `other` into this table.
    ///
    /// # Errors
    ///
    /// Returns [`EncodeError`] naming two words when `other` holds a word whose key this table gives another.
    pub fn append(&mut self, other: WordTable) -> Result<(), EncodeError> {
        let words = Arc::make_mut(&mut self.words);
        for (key, word) in other.words.iter() {
            add(words, *key, *word).map_err(|shared| EncodeError::OtherString(shared.to_string()))?;
        }

        Ok(())
    }

    /// How many words the table holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// Whether the table holds no word.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

/// The table's words as their bytes, in the order of their keys, so a table encodes to the same bytes whatever order
/// its words joined it in.
impl Serialize for WordTable {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut words: Vec<(&u64, &Word)> = self.words.iter().collect();
        words.sort_unstable_by_key(|(key, _)| **key);

        serializer.collect_seq(words.into_iter().map(|(_, word)| Text(*word)))
    }
}

impl<'de> Deserialize<'de> for WordTable {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let texts = Vec::<Text>::deserialize(deserializer)?;
        let mut words = Words::with_capacity_and_hasher(texts.len(), FixedState::default());
        for Text(word) in texts {
            add(&mut words, key(word), word).map_err(serde::de::Error::custom)?;
        }

        Ok(Self { words: Arc::new(words) })
    }
}

/// A word as its bytes, whatever encoding runs.
struct Text(Word);

impl Serialize for Text {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_bytes(self.0.as_bytes())
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Bytes;

        impl serde::de::Visitor<'_> for Bytes {
            type Value = Text;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a word's bytes")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Text, E>
            where
                E: serde::de::Error,
            {
                Ok(Text(Word::new(bytes)))
            }
        }

        deserializer.deserialize_bytes(Bytes)
    }
}

/// Two words that share a key.
struct SharedKey {
    key: u64,
    held: Word,
    added: Word,
}

impl fmt::Display for SharedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the words `{}` and `{}` share the key {:016x}", self.held, self.added, self.key)
    }
}

fn key(word: Word) -> u64 {
    xxh3_64(word.as_bytes())
}

fn add(words: &mut Words, key: u64, word: Word) -> Result<(), SharedKey> {
    match words.entry(key) {
        Entry::Occupied(held) if *held.get() != word => Err(SharedKey { key, held: *held.get(), added: word }),
        Entry::Occupied(_) => Ok(()),
        Entry::Vacant(vacant) => {
            vacant.insert(word);

            Ok(())
        }
    }
}

/// The key `word` writes as in the encode that runs on this thread, which that encode's table gains, or none when no
/// encode runs.
pub(crate) fn encoded(word: Word) -> Option<Result<u64, String>> {
    ENCODING.with_borrow_mut(|words| {
        words.as_mut().map(|words| {
            let key = key(word);

            add(words, key, word).map(|()| key).map_err(|shared| shared.to_string())
        })
    })
}

/// Whether a decode runs on this thread.
pub(crate) fn decoding() -> bool {
    DECODING.with_borrow(Option::is_some)
}

/// The word of `key` in the table of the decode that runs on this thread.
pub(crate) fn decoded(key: u64) -> Option<Word> {
    DECODING.with_borrow(|words| words.as_ref().and_then(|words| words.get(&key).copied()))
}

/// The bytes of `value` with the table of its words before it, which [`decode`] reads alone.
///
/// # Errors
///
/// Returns [`EncodeError`] when `value` does not encode, or two of its words share a key, which the error names.
pub fn encode<T>(value: &T) -> Result<Vec<u8>, EncodeError>
where
    T: Serialize + ?Sized,
{
    let mut table = WordTable::default();
    let encoded = table.encode(value)?;
    let mut bytes = bincode::serde::encode_to_vec(&table, standard())?;
    bytes.extend(encoded);

    Ok(bytes)
}

/// The value [`encode`] wrote into `bytes`, read through the table before it.
///
/// # Errors
///
/// Returns [`DecodeError`] when `bytes` hold no table, or no such value after it.
pub fn decode<T>(bytes: &[u8]) -> Result<T, DecodeError>
where
    T: DeserializeOwned,
{
    let (table, read) = bincode::serde::decode_from_slice::<WordTable, _>(bytes, standard())?;

    table.decode(bytes.get(read..).unwrap_or_default())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_value_writes_each_word_once_and_decodes_back_equal() {
        let long = Word::new(b"App\\Billing\\Invoices\\InvoiceRepository");
        let short = Word::new(b"id");
        let value: Vec<(Word, Word)> = std::iter::repeat_n((long, short), 200).collect();

        let bytes = encode(&value).expect("the value encodes");

        let text = long.as_bytes();
        let held = bytes.windows(text.len()).filter(|window| *window == text).count();
        assert_eq!(held, 1, "the long word is written once, in the table");
        assert_eq!(decode::<Vec<(Word, Word)>>(&bytes).expect("the value decodes"), value);
    }

    #[test]
    fn values_encoded_through_one_table_decode_back_through_it() {
        let first = vec![Word::new(b"App\\Orders\\Order"), Word::new(b"total")];
        let second = (Word::new(b"total"), Word::new(b"App\\Orders\\OrderLine"));
        let mut table = WordTable::default();

        let first_bytes = table.encode(&first).expect("the first value encodes");
        let second_bytes = table.encode(&second).expect("the second value encodes");
        let stored = bincode::serde::encode_to_vec(&table, standard()).expect("the table encodes");
        let (read, _) =
            bincode::serde::decode_from_slice::<WordTable, _>(&stored, standard()).expect("the table decodes");

        assert_eq!(table.len(), 3);
        assert_eq!(read.decode::<Vec<Word>>(&first_bytes).expect("the first value decodes"), first);
        assert_eq!(read.decode::<(Word, Word)>(&second_bytes).expect("the second value decodes"), second);
    }
}
