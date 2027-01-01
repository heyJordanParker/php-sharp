//! The texts of the compiler's own that what it declares holds, such as a visibility's name, and how a file keeps one.

/// A text the compiler holds as long as it runs.
pub(crate) type FixedBytes = &'static [u8];
pub(crate) type FixedText = &'static str;

/// Writes a [`FixedBytes`] and reads it back.
#[cfg(feature = "llvm")]
pub(crate) mod bytes {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use std::sync::PoisonError;

    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serializer;

    use super::FixedBytes;

    /// Each text that was read, once. There are as few of them as the compiler writes.
    static READ: Mutex<BTreeSet<FixedBytes>> = Mutex::new(BTreeSet::new());

    /// The text, held as long as the compiler runs.
    pub(in crate::fixed) fn held(text: &[u8]) -> FixedBytes {
        let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);

        read.get(text).copied().unwrap_or_else(|| {
            let text: FixedBytes = Box::leak(text.into());
            read.insert(text);

            text
        })
    }

    pub(crate) fn serialize<S>(text: &FixedBytes, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_bytes(text)
    }

    pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<FixedBytes, D::Error>
    where
        D: Deserializer<'de>,
    {
        <&[u8]>::deserialize(deserializer).map(held)
    }
}

/// Writes an optional [`FixedBytes`] and reads it back.
#[cfg(feature = "llvm")]
pub(crate) mod maybe {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serialize;
    use serde::Serializer;

    use super::FixedBytes;
    use super::bytes::held;

    pub(crate) fn serialize<S>(text: &Option<FixedBytes>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        text.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<Option<FixedBytes>, D::Error>
    where
        D: Deserializer<'de>,
    {
        <Option<Vec<u8>>>::deserialize(deserializer).map(|text| text.map(|text| held(&text)))
    }
}

/// Writes a [`FixedText`] and reads it back.
#[cfg(feature = "llvm")]
pub(crate) mod text {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serializer;
    use serde::de::Error;

    use super::FixedText;
    use super::bytes::held;

    pub(crate) fn serialize<S>(text: &FixedText, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(text)
    }

    pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<FixedText, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = <&str>::deserialize(deserializer)?;

        std::str::from_utf8(held(text.as_bytes())).map_err(D::Error::custom)
    }
}

/// Writes what is given, or why it is not, and reads it back.
#[cfg(feature = "llvm")]
pub(crate) mod refused {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serialize;
    use serde::Serializer;
    use serde::de::Error;

    use super::FixedText;
    use super::bytes::held;

    pub(crate) fn serialize<T, S>(given: &Result<T, FixedText>, serializer: S) -> Result<S::Ok, S::Error>
    where
        T: Serialize,
        S: Serializer,
    {
        given.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, T, D>(deserializer: D) -> Result<Result<T, FixedText>, D::Error>
    where
        T: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Ok(match <Result<T, String>>::deserialize(deserializer)? {
            Ok(given) => Ok(given),
            Err(why) => Err(std::str::from_utf8(held(why.as_bytes())).map_err(D::Error::custom)?),
        })
    }
}

/// Refuses to write the number a run gave a type, which names nothing in another run. A variant that is skipped instead
/// moves the place each variant after it is read by.
#[cfg(feature = "llvm")]
pub(crate) mod numbered {
    use serde::Deserializer;
    use serde::Serializer;
    use serde::de::Error as _;
    use serde::ser::Error as _;

    const WHY: &str = "the number of a type is of one run";

    pub(crate) fn serialize<S>(_: &u32, _: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        Err(S::Error::custom(WHY))
    }

    pub(crate) fn deserialize<'de, D>(_: D) -> Result<u32, D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(D::Error::custom(WHY))
    }
}
