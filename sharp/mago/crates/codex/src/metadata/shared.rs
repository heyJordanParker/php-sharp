use std::ops::Deref;
use std::ops::DerefMut;
use std::sync::Arc;
#[cfg(feature = "serde")]
use std::sync::Mutex;
use std::sync::OnceLock;
#[cfg(feature = "serde")]
use std::sync::PoisonError;

#[cfg(feature = "serde")]
use bytes::Bytes;
#[cfg(feature = "serde")]
use mago_word::Word;

use mago_database::file::FileId;

use crate::metadata::flags::MetadataFlags;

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

/// What a walk over every entry asks of each, which an entry that holds only its stored bytes answers too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Head {
    pub flags: MetadataFlags,
    /// The file that declares it.
    pub file_id: Option<FileId>,
}

impl Head {
    /// The head of a value no walk asks anything.
    pub const NONE: Self = Self { flags: MetadataFlags::empty(), file_id: None };
}

/// A value with a [`Head`].
pub trait Headed {
    fn head(&self) -> Head {
        Head::NONE
    }
}

struct Entry<T> {
    /// The value, apart from the entry, which would hold room for a whole value beside the bytes of one nothing read.
    value: OnceLock<Box<T>>,
    /// The head of the value the stored bytes encode, until it is decoded, which has its own.
    #[cfg(feature = "serde")]
    head: Head,
    /// What a deserialized entry decodes its value from, until it is read.
    #[cfg(feature = "serde")]
    stored: Mutex<Option<Box<Stored<T>>>>,
}

/// The decode of an entry's stored bytes, read with the word table they were stored under, or with none.
#[cfg(feature = "serde")]
type Decode<T> = fn(&[u8], Option<Arc<[Word]>>) -> T;

#[cfg(feature = "serde")]
struct Stored<T> {
    bytes: Bytes,
    table: Option<Arc<[Word]>>,
    decode: Decode<T>,
}

impl<T> Entry<T> {
    fn of(value: T) -> Self {
        Self {
            value: OnceLock::from(Box::new(value)),
            #[cfg(feature = "serde")]
            head: Head::NONE,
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

    /// Whether the entry holds its value: one made from a value always does, and a deserialized one once it is first
    /// read.
    #[inline]
    #[must_use]
    pub fn is_decoded(&self) -> bool {
        self.0.value.get().is_some()
    }
}

impl<T: Headed> Shared<T> {
    /// The value's head, which decodes nothing.
    #[inline]
    #[must_use]
    pub fn head(entry: &Self) -> Head {
        #[cfg(feature = "serde")]
        {
            entry.0.value.get().map_or(entry.0.head, |value| value.head())
        }
        #[cfg(not(feature = "serde"))]
        {
            entry.0.value().head()
        }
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

/// An entry as it is stored: the value's head, then the value, encoded.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
struct Encoded {
    head: Head,
    #[serde(with = "encoded_bytes")]
    bytes: Bytes,
}

/// Encodes the entry's value, decoded first when it was never read, into bytes under the thread's installed word
/// table, and writes them as one byte string, so a decode of the part skips an entry it doesn't read.
#[cfg(feature = "serde")]
impl<T: serde::Serialize + Headed> serde::Serialize for Shared<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let bytes = bincode::serde::encode_to_vec(&**self, bincode::config::standard())
            .map_err(<S::Error as serde::ser::Error>::custom)?;

        Encoded { head: Self::head(self), bytes: bytes.into() }.serialize(serializer)
    }
}

/// Reads the entry's bytes and the word table installed now, and decodes the value on its first read.
#[cfg(feature = "serde")]
impl<'de, T: serde::de::DeserializeOwned> serde::Deserialize<'de> for Shared<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let Encoded { head, bytes } = Encoded::deserialize(deserializer)?;
        let stored = Stored { bytes, table: Word::current_table(), decode: decode_stored::<T> };

        Ok(Self(Arc::new(Entry { value: OnceLock::new(), head, stored: Mutex::new(Some(Box::new(stored))) })))
    }
}

/// The bytes of an entry as one byte string.
#[cfg(feature = "serde")]
mod encoded_bytes {
    use bytes::Bytes;
    use serde::Deserializer;
    use serde::Serializer;

    use super::SHARED;

    pub(super) fn serialize<S>(bytes: &Bytes, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_bytes(bytes)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Bytes, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = Bytes;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the bytes of an entry")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                let shared = SHARED.with_borrow(|shared| {
                    shared
                        .as_ref()
                        .filter(|shared| {
                            let (all, held) = (shared.as_ptr_range(), bytes.as_ptr_range());

                            all.start <= held.start && held.end <= all.end
                        })
                        .map(|shared| shared.slice_ref(bytes))
                });

                Ok(shared.unwrap_or_else(|| Bytes::copy_from_slice(bytes)))
            }
        }

        deserializer.deserialize_bytes(Visitor)
    }
}

#[cfg(feature = "serde")]
std::thread_local! {
    /// The bytes an entry that is decoded on this thread keeps a part of, where it lies in them, in place of a copy.
    static SHARED: std::cell::RefCell<Option<Bytes>> = const { std::cell::RefCell::new(None) };
}

/// Runs `decode`, in which each [`Shared`] read from a part of `bytes` holds that part with no copy, such as one of a
/// mapped file, so a large part whose entries nothing reads takes no memory for them.
#[cfg(feature = "serde")]
pub fn sharing<T>(bytes: &Bytes, decode: impl FnOnce() -> T) -> T {
    /// Puts back what the thread shared before, also when the decode unwinds.
    struct Installed(Option<Bytes>);

    impl Drop for Installed {
        fn drop(&mut self) {
            SHARED.with_borrow_mut(|shared| std::mem::swap(shared, &mut self.0));
        }
    }

    let installed = Installed(SHARED.replace(Some(bytes.clone())));
    let value = decode();
    drop(installed);

    value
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
