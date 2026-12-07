use std::ops::Deref;
use std::ops::DerefMut;
use std::sync::Arc;
#[cfg(feature = "serde")]
use std::sync::Mutex;
use std::sync::OnceLock;
#[cfg(feature = "serde")]
use std::sync::PoisonError;

#[cfg(feature = "serde")]
use mago_word::Word;

/// An entry of a [`CodebaseMetadata`](super::CodebaseMetadata) map that every copy of the codebase shares until one
/// of them changes it.
///
/// Cloning the codebase copies a pointer per entry, and the first write to an entry through [`DerefMut`] copies that
/// entry alone. So a codebase built on the prelude, as each analysis is, copies only the prelude entries it changes.
///
/// An entry that is deserialized holds its stored bytes, and the word table that was installed when they were read.
/// It decodes them on its first read through [`Deref`], so an entry nothing reads is never decoded.
pub struct Shared<T>(Arc<Entry<T>>);

struct Entry<T> {
    value: OnceLock<T>,
    /// What a deserialized entry decodes its value from, until it is read.
    #[cfg(feature = "serde")]
    stored: Mutex<Option<Box<Stored<T>>>>,
}

/// The decode of an entry's stored bytes, read with the word table they were stored under, or with none.
#[cfg(feature = "serde")]
type Decode<T> = fn(&[u8], Option<Arc<[Word]>>) -> T;

#[cfg(feature = "serde")]
struct Stored<T> {
    bytes: Box<[u8]>,
    table: Option<Arc<[Word]>>,
    decode: Decode<T>,
}

impl<T> Entry<T> {
    fn of(value: T) -> Self {
        Self {
            value: OnceLock::from(value),
            #[cfg(feature = "serde")]
            stored: Mutex::new(None),
        }
    }

    /// The entry's value, decoded from its stored bytes when this is the first read.
    #[allow(clippy::expect_used, reason = "an entry holds its value or its stored bytes")]
    #[inline]
    fn value(&self) -> &T {
        #[cfg(feature = "serde")]
        {
            self.value.get_or_init(|| {
                let stored = self
                    .stored
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                    .expect("an entry that holds no value holds its stored bytes");

                (stored.decode)(&stored.bytes, stored.table)
            })
        }
        #[cfg(not(feature = "serde"))]
        {
            self.value.get().expect("an entry holds its value")
        }
    }
}

impl<T: Clone> Clone for Entry<T> {
    fn clone(&self) -> Self {
        Self::of(self.value().clone())
    }
}

impl<T> Shared<T> {
    #[inline]
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(Arc::new(Entry::of(value)))
    }

    /// Whether `a` and `b` are the same copy of an entry, which no write changed since one was cloned from the other.
    #[inline]
    #[must_use]
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        Arc::ptr_eq(&a.0, &b.0)
    }
}

impl<T: Clone> Shared<T> {
    /// The entry's value, copied out only when another copy of the codebase still shares it.
    ///
    /// # Panics
    ///
    /// Panics when the entry holds stored bytes that don't decode, which no entry this type serialized does.
    #[allow(clippy::expect_used, reason = "the entry's value is decoded before it is taken")]
    #[inline]
    #[must_use]
    pub fn into_inner(self) -> T {
        self.0.value();

        Arc::unwrap_or_clone(self.0).value.into_inner().expect("an entry's value is decoded")
    }
}

impl<T> Clone for Shared<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> From<T> for Shared<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Shared").field(&**self).finish()
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Self::ptr_eq(self, other) || **self == **other
    }
}

impl<T: Eq> Eq for Shared<T> {}

impl<T> Deref for Shared<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        self.0.value()
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    #[allow(clippy::expect_used, reason = "the entry's value is decoded before it is borrowed")]
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        self.0.value();

        Arc::make_mut(&mut self.0).value.get_mut().expect("an entry's value is decoded")
    }
}

/// Encodes the entry's value, decoded first when it was never read, into bytes under the thread's installed word
/// table, and writes them as one byte string, so a decode of the part skips an entry it doesn't read.
#[cfg(feature = "serde")]
impl<T: serde::Serialize> serde::Serialize for Shared<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let bytes = bincode::serde::encode_to_vec(&**self, bincode::config::standard())
            .map_err(<S::Error as serde::ser::Error>::custom)?;

        serializer.serialize_bytes(&bytes)
    }
}

/// Reads the entry's bytes and the word table installed now, and decodes the value on its first read.
#[cfg(feature = "serde")]
impl<'de, T: serde::de::DeserializeOwned> serde::Deserialize<'de> for Shared<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Bytes;

        impl serde::de::Visitor<'_> for Bytes {
            type Value = Vec<u8>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the bytes of an entry")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(bytes.to_vec())
            }

            fn visit_byte_buf<E>(self, bytes: Vec<u8>) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(bytes)
            }
        }

        let bytes = deserializer.deserialize_byte_buf(Bytes)?;
        let stored =
            Stored { bytes: bytes.into_boxed_slice(), table: Word::current_table(), decode: decode_stored::<T> };

        Ok(Self(Arc::new(Entry { value: OnceLock::new(), stored: Mutex::new(Some(Box::new(stored))) })))
    }
}

/// The value `bytes` encode, read with the word table they were stored under, or with none.
#[cfg(feature = "serde")]
#[allow(clippy::expect_used, reason = "the bytes were encoded by this entry's own serialization")]
fn decode_stored<T>(bytes: &[u8], table: Option<Arc<[Word]>>) -> T
where
    T: serde::de::DeserializeOwned,
{
    let decode = || bincode::serde::decode_from_slice::<T, _>(bytes, bincode::config::standard());
    let decoded = match table {
        Some(table) => Word::with_table(table, decode),
        None => Word::without_table(decode),
    };

    decoded.expect("a stored entry decodes").0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_shares_its_entry_until_it_writes_and_then_owns_it_alone() {
        let original = Shared::new(vec![1]);
        let mut copy = original.clone();
        assert!(Arc::ptr_eq(&original.0, &copy.0));

        copy.push(2);

        assert_eq!(*original, [1]);
        assert_eq!(*copy, [1, 2]);
        assert!(!Arc::ptr_eq(&original.0, &copy.0));
    }
}

#[cfg(all(test, feature = "serde"))]
#[allow(clippy::unwrap_used)]
mod stored_entries {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;

    use mago_word::Word;
    use mago_word::word;

    use super::*;

    static DECODES: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug, PartialEq, serde::Serialize)]
    struct Counted(u32);

    impl<'de> serde::Deserialize<'de> for Counted {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            DECODES.fetch_add(1, Ordering::SeqCst);

            u32::deserialize(deserializer).map(Counted)
        }
    }

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Named(Word);

    fn encode(value: &impl serde::Serialize) -> Vec<u8> {
        bincode::serde::encode_to_vec(value, bincode::config::standard()).unwrap()
    }

    fn decode<T>(bytes: &[u8]) -> T
    where
        T: serde::de::DeserializeOwned,
    {
        bincode::serde::decode_from_slice(bytes, bincode::config::standard()).unwrap().0
    }

    #[test]
    fn an_entry_decodes_on_its_first_read_and_a_never_read_entry_is_never_decoded() {
        let bytes = encode(&vec![Shared::new(Counted(1)), Shared::new(Counted(2))]);
        let before = DECODES.load(Ordering::SeqCst);

        let entries: Vec<Shared<Counted>> = decode(&bytes);

        assert_eq!(DECODES.load(Ordering::SeqCst) - before, 0, "a decode of the part decoded an entry");
        assert_eq!(*entries[0], Counted(1));
        assert_eq!(DECODES.load(Ordering::SeqCst) - before, 1, "the first read didn't decode its entry once");
        assert_eq!(*entries[0], Counted(1));
        assert_eq!(DECODES.load(Ordering::SeqCst) - before, 1, "a second read decoded the entry again");
    }

    #[test]
    fn a_stored_entry_read_during_an_encode_is_written_with_that_encodes_table() {
        let (bytes, words) = Word::with_indexes(|| encode(&Shared::new(Named(word("alpha")))));
        let stored: Shared<Named> = Word::with_table(words, || decode(&bytes));
        let after = word("gamma");

        let (_, part_words) = Word::with_indexes(|| {
            assert_eq!(*stored, Named(word("alpha")));

            encode(&(&stored, after))
        });

        assert!(part_words.contains(&after), "the word after the first read was written as bytes, not as an index");
        assert!(part_words.contains(&word("alpha")));
    }

    #[test]
    fn a_first_read_during_another_parts_encode_keeps_that_parts_word_table() {
        let after = word("delta");

        let (_, words) = Word::with_indexes(|| {
            Word::with_table(vec![word("epsilon")], || ());

            encode(&after)
        });

        assert_eq!(words, vec![after]);
    }
}
