use std::borrow::Cow;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

/// A PHP value as it crosses between Mago and the engine.
///
/// A list is a PHP array with the keys 0, 1, 2 and on in order, and a map is any other PHP array. A map's key that
/// reads as a decimal integer becomes an integer key, as it does in a PHP array literal.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[allow(clippy::unsafe_derive_deserialize)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Vec<u8>, Value)>),
    /// An object of the loaded class `class`, with no constructor run, and each instance property the class declares
    /// set once to its value, which its type takes as it is.
    Object {
        class: Cow<'static, str>,
        properties: Vec<(Cow<'static, str>, Value)>,
    },
    /// The case `case` of the loaded enum `enumeration`.
    Case {
        enumeration: Cow<'static, str>,
        case: Cow<'static, str>,
    },
    /// The value the `Arc` holds, which one write writes the first time it meets that `Arc`, and gives each later place
    /// it appears as that same PHP value, by its refcount, as every place of an enum's case holds one object. Only a
    /// write reads it, so nothing stores it.
    #[serde(skip)]
    Shared(Arc<Value>),
}

/// The clock whose limit stopped a call that made no progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    /// The CPU time of the thread that runs the call, which a call that runs uses, and a machine that starves the
    /// thread of CPU never does.
    Cpu,
    /// Wall time, which passes however the call spends it, as when it sleeps or waits on a lock.
    Wall,
}

impl fmt::Display for Clock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cpu => write!(formatter, "CPU time"),
            Self::Wall => write!(formatter, "wall time"),
        }
    }
}

/// An exception a call or a script threw: its class, its message, and the file and line it was thrown at.
///
/// A `CompileError` the engine throws for a PHP# file it refuses to load names that file. It displays as
/// `Class: message in file:line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thrown {
    pub class: String,
    pub message: String,
    pub file: PathBuf,
    pub line: i64,
}

impl fmt::Display for Thrown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.class.is_empty() {
            return write!(formatter, "{}", self.message);
        }

        write!(formatter, "{}: {} in {}:{}", self.class, self.message, self.file.display(), self.line)
    }
}
