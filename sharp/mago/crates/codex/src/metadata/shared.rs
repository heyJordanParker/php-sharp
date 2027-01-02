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
    stored: Mutex<Option<Stored<T>>>,
}

/// The decode of an entry's stored bytes, read with the word table they were stored under, or with none.
#[cfg(feature = "serde")]
type Decode<T> = fn(StoredBytes, Option<Arc<[Word]>>) -> T;

#[cfg(feature = "serde")]
struct Stored<T> {
    bytes: StoredBytes,
    table: Option<Arc<[Word]>>,
    decode: Decode<T>,
}

/// The stored bytes of an entry.
#[cfg(feature = "serde")]
enum StoredBytes {
    Own(Box<[u8]>),
    /// Some bytes of the part the entry was read from, which its entries hold together.
    OfPart(Part, std::ops::Range<usize>),
}

#[cfg(feature = "serde")]
impl Deref for StoredBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Own(bytes) => bytes,
            Self::OfPart(part, range) => &part.bytes()[range.clone()],
        }
    }
}

/// The blob of a codebase part, which the entries read from it keep in place of a copy of their own bytes each. Their
/// bytes stand after all else it holds, so what reads the part reads none of them.
#[cfg(feature = "serde")]
#[derive(Clone)]
pub(super) enum Part {
    /// Bytes the program holds.
    Embedded(&'static [u8]),
    Read(Arc<Vec<u8>>),
}

#[cfg(feature = "serde")]
impl Part {
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            Self::Embedded(bytes) => bytes,
            Self::Read(bytes) => bytes,
        }
    }
}

/// What the thread does with the bytes of each entry it encodes or decodes: with none installed, they stand where the
/// entry does.
#[cfg(feature = "serde")]
enum Entries {
    /// Puts them here, in order.
    Written(Vec<u8>),
    /// Takes them from the part, from this place on, in the order they were put.
    Read(Part, usize),
}

#[cfg(feature = "serde")]
std::thread_local! {
    static ENTRIES: std::cell::RefCell<Option<Entries>> = const { std::cell::RefCell::new(None) };
}

/// Runs `work` with `entries` installed, and gives what it returned with what is installed after it.
#[cfg(feature = "serde")]
fn with_entries<T>(entries: Option<Entries>, work: impl FnOnce() -> T) -> (T, Option<Entries>) {
    /// Puts back what the thread had before, also when the work unwinds.
    struct Installed(Option<Option<Entries>>);

    impl Drop for Installed {
        fn drop(&mut self) {
            if let Some(before) = self.0.take() {
                ENTRIES.set(before);
            }
        }
    }

    let mut installed = Installed(Some(ENTRIES.replace(entries)));
    let value = work();
    let after = ENTRIES.replace(installed.0.take().flatten());

    (value, after)
}

/// The bytes of `value` without its words' table: the length of what follows but for the entries' bytes, then `value`,
/// then the bytes of its entries.
#[cfg(feature = "serde")]
pub(super) fn encode_contents(value: &impl serde::Serialize) -> Result<Vec<u8>, bincode::error::EncodeError> {
    let config = bincode::config::standard();
    let encode = || bincode::serde::encode_to_vec(value, config);
    let (contents, entries) = with_entries(Some(Entries::Written(Vec::new())), encode);
    let contents = contents?;
    let mut bytes = bincode::serde::encode_to_vec(contents.len(), config)?;
    bytes.extend(contents);
    if let Some(Entries::Written(entries)) = entries {
        bytes.extend(entries);
    }

    Ok(bytes)
}

/// The value [`encode_contents`] wrote into `part` at `start`, or one the value starts with.
#[cfg(feature = "serde")]
pub(super) fn decode_contents<T>(part: Part, start: usize) -> Result<T, bincode::error::DecodeError>
where
    T: serde::de::DeserializeOwned,
{
    let config = bincode::config::standard();
    let invalid = || bincode::error::DecodeError::Other("a part ends before what it holds");
    let rest = part.bytes().get(start..).ok_or_else(invalid)?;
    let (length, read) = bincode::serde::decode_from_slice::<usize, _>(rest, config)?;
    let start = start + read;
    let end = start.checked_add(length).ok_or_else(invalid)?;
    let held = part.clone();
    let contents = held.bytes().get(start..end).ok_or_else(invalid)?;
    let decode = || bincode::serde::decode_from_slice::<T, _>(contents, config);
    let (decoded, _) = with_entries(Some(Entries::Read(part, end)), decode);

    Ok(decoded?.0)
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

                Box::new((stored.decode)(stored.bytes, stored.table))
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
        let range = 0..part.len();
        let bytes = StoredBytes::OfPart(Part::Read(Arc::new(part)), range);

        Self::stored(Stored { bytes, table: None, decode: decode_stored_part::<T> })
    }

    fn stored(stored: Stored<T>) -> Self {
        Self(Arc::new(Entry { value: OnceLock::new(), stored: Mutex::new(Some(stored)) }))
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
/// table, and writes their length, with the bytes among those of the part's entries, or after it when no part is
/// encoded, so a decode of the part skips an entry it doesn't read.
#[cfg(feature = "serde")]
impl<T: serde::Serialize> serde::Serialize for Shared<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // What an entry holds is decoded with it, so an entry in it stands in its bytes.
        let (bytes, _) = with_entries(None, || bincode::serde::encode_to_vec(&**self, bincode::config::standard()));
        let bytes = bytes.map_err(<S::Error as serde::ser::Error>::custom)?;
        let is_put = ENTRIES.with_borrow_mut(|entries| match entries {
            Some(Entries::Written(entries)) => {
                entries.extend(&bytes);

                true
            }
            _ => false,
        });

        if is_put { serializer.serialize_u64(bytes.len() as u64) } else { serializer.serialize_bytes(&bytes) }
    }
}

/// Reads where the entry's bytes stand, or the bytes, and the word table installed now, and decodes the value on its
/// first read.
#[cfg(feature = "serde")]
impl<'de, T: serde::de::DeserializeOwned> serde::Deserialize<'de> for Shared<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Bytes;

        impl serde::de::Visitor<'_> for Bytes {
            type Value = Box<[u8]>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the bytes of an entry")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(bytes.into())
            }

            fn visit_byte_buf<E>(self, bytes: Vec<u8>) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(bytes.into_boxed_slice())
            }
        }

        let bytes = if ENTRIES.with_borrow(Option::is_some) {
            let length = usize::deserialize(deserializer)?;
            let taken = ENTRIES.with_borrow_mut(|entries| match entries {
                Some(Entries::Read(part, next)) => {
                    let end = next.checked_add(length).filter(|end| *end <= part.bytes().len())?;

                    Some(StoredBytes::OfPart(part.clone(), std::mem::replace(next, end)..end))
                }
                _ => None,
            });

            taken.ok_or_else(|| <D::Error as serde::de::Error>::custom("a part ends before its entries' bytes"))?
        } else {
            StoredBytes::Own(deserializer.deserialize_bytes(Bytes)?)
        };

        Ok(Self::stored(Stored { bytes, table: Word::current_table(), decode: decode_stored::<T> }))
    }
}

/// The value `bytes` encode, read with the word table they were stored under, or with none.
#[cfg(feature = "serde")]
#[allow(clippy::expect_used, reason = "the bytes were encoded by this entry's own serialization")]
fn decode_stored<T>(bytes: StoredBytes, table: Option<Arc<[Word]>>) -> T
where
    T: serde::de::DeserializeOwned,
{
    let decode =
        || with_entries(None, || bincode::serde::decode_from_slice::<T, _>(&bytes, bincode::config::standard())).0;
    let decoded = match table {
        Some(table) => Word::with_table(table, decode),
        None => Word::without_table(decode),
    };

    decoded.expect("a stored entry decodes").0
}

/// The value of the part whose blob is `bytes`.
#[cfg(feature = "serde")]
#[allow(clippy::expect_used, reason = "the bytes were encoded by `encode_part`")]
fn decode_stored_part<T>(bytes: StoredBytes, _: Option<Arc<[Word]>>) -> T
where
    T: serde::de::DeserializeOwned,
{
    let part = match bytes {
        StoredBytes::OfPart(part, _) => part,
        StoredBytes::Own(bytes) => Part::Read(Arc::new(bytes.into_vec())),
    };

    super::decode_whole_part(part).expect("a stored part decodes")
}
