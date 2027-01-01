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
/// It decodes them on its first read through [`Deref`], so an entry nothing reads is never decoded, and holds no room
/// for a value until then.
pub struct Shared<T>(Arc<Entry<T>>);

struct Entry<T> {
    /// The value, apart from the entry, which would hold room for a whole value beside the bytes of one nothing read.
    value: OnceLock<Box<T>>,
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
            value: OnceLock::from(Box::new(value)),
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

                Box::new((stored.decode)(&stored.bytes, stored.table))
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

    /// Decodes the entry's value now, when nothing read it yet.
    pub(crate) fn decode(&self) {
        self.0.value();
    }

    /// Whether the entry holds its value: one made from a value always does, and a deserialized one once it is first
    /// read.
    #[inline]
    #[must_use]
    pub fn is_decoded(&self) -> bool {
        self.0.value.get().is_some()
    }
}

#[cfg(feature = "serde")]
impl<T: serde::de::DeserializeOwned> Shared<T> {
    /// The entry whose value `part` holds, as [`encode_part`](super::encode_part) encodes it, decoded on its first
    /// read.
    #[must_use]
    pub fn from_part(part: Vec<u8>) -> Self {
        Self::stored(Stored { bytes: part.into_boxed_slice(), table: None, decode: decode_stored_part::<T> })
    }

    fn stored(stored: Stored<T>) -> Self {
        Self(Arc::new(Entry { value: OnceLock::new(), stored: Mutex::new(Some(Box::new(stored))) }))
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

        *Arc::unwrap_or_clone(self.0).value.into_inner().expect("an entry's value is decoded")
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

#[allow(clippy::into_iter_without_iter, reason = "the value's own `iter` is reached through `Deref`")]
impl<'entry, T> IntoIterator for &'entry Shared<T>
where
    &'entry T: IntoIterator,
{
    type Item = <&'entry T as IntoIterator>::Item;
    type IntoIter = <&'entry T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (**self).into_iter()
    }
}

impl<T> IntoIterator for Shared<T>
where
    T: Clone + IntoIterator,
{
    type Item = T::Item;
    type IntoIter = T::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.into_inner().into_iter()
    }
}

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

        Ok(Self::stored(stored))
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

/// The value the part `bytes` encode.
#[cfg(feature = "serde")]
#[allow(clippy::expect_used, reason = "the bytes were encoded by `encode_part`")]
fn decode_stored_part<T>(bytes: &[u8], _: Option<Arc<[Word]>>) -> T
where
    T: serde::de::DeserializeOwned,
{
    super::decode_part(bytes).expect("a stored part decodes")
}
