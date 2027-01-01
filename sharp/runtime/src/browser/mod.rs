//! The part of the runtime the browser alone has: the page, its events, its memory, and what stands there for the
//! modules that need what no browser has, such as files, processes and threads.

pub mod library;
pub mod memory;
pub(crate) mod numbers;
pub mod owners;
pub mod packages;
pub mod page;
pub mod patterns;
pub mod remember;
pub(crate) mod search;
pub mod tasks;
pub mod zones;

/// PHP's regular expressions, which the browser's own engine reads.
pub mod pcre {
    use crate::Warn;

    #[derive(Debug, PartialEq, Eq)]
    pub struct PregError;

    pub fn preg_test(pattern: &[u8], subject: &[u8], _: &mut Warn<'_>) -> Result<bool, PregError> {
        super::patterns::test(pattern, subject).ok_or(PregError)
    }
}

/// PHP's built-in classes, which no object in the browser is of.
pub mod classes {
    /// No object is a key of a `WeakMap`.
    pub mod weak_map {
        #[unsafe(no_mangle)]
        pub(crate) extern "C" fn sharp_weak_freed(_: u32) {}
    }

    pub mod std_class {
        use crate::mixed::Array;
        use crate::mixed::Mixed;
        use crate::value::Reference;

        pub(crate) fn properties(_: &Reference) -> Option<Array> {
            None
        }

        #[must_use]
        pub fn to_array(_: &Mixed) -> Array {
            Array::new()
        }

        #[must_use]
        pub fn to_object(value: &Mixed) -> Mixed {
            value.clone()
        }
    }

    pub mod date_time {
        use std::cmp::Ordering;

        use crate::mixed::Array;
        use crate::value::Reference;

        pub(crate) fn array(_: &Reference) -> Option<Array> {
            None
        }

        pub(crate) fn compared(_: &Reference, _: &Reference) -> Option<Ordering> {
            None
        }
    }
}

/// One thread runs the page, so no run of a `parallel()` shares an object with another.
pub mod parallel {
    use std::ffi::c_void;

    pub(crate) fn running() -> bool {
        false
    }

    pub(crate) fn numbers() -> Option<*mut c_void> {
        None
    }
}

/// No class has a `__destruct` in the browser.
pub mod destructors {
    use std::ptr::NonNull;

    use crate::value::Header;

    pub(crate) unsafe extern "C" fn sharp_destruct(_: NonNull<Header>) -> bool {
        false
    }
}

/// PHP's `mt_rand`, over the browser's own random numbers.
pub mod mt {
    #[link(wasm_import_module = "sharp")]
    unsafe extern "C" {
        /// A random number from 0 to before 1.
        safe fn random() -> f64;
    }

    pub(crate) fn below_count(count: usize) -> usize {
        (random() * count as f64) as usize
    }
}

/// No value in the browser holds a file or a process.
pub mod resource {
    use crate::mixed::Mixed;

    #[derive(Debug, Clone)]
    pub struct Resource(crate::value::Reference);

    impl Resource {
        #[must_use]
        pub fn id(&self) -> i64 {
            0
        }

        #[must_use]
        pub fn text(&self) -> Vec<u8> {
            Vec::new()
        }

        #[must_use]
        pub fn is_open(&self) -> bool {
            false
        }

        pub(crate) fn same(&self, other: &Self) -> bool {
            self.0.same(&other.0)
        }
    }

    #[must_use]
    pub fn is_resource(_: &Mixed) -> bool {
        false
    }
}

pub mod var {
    use crate::Warn;
    use crate::mixed::Mixed;
    use crate::names::Shape;
    use crate::value::Reference;

    pub(crate) fn shape(_: &Reference) -> Option<Shape> {
        None
    }

    /// # Errors
    ///
    /// Always, since the page stores no serialized value.
    pub fn unserialize(_: &[u8], _: &mut Warn<'_>) -> Result<Mixed, (&'static [u8], String)> {
        Err((b"Exception", "the browser reads no serialized value".to_owned()))
    }
}

/// The keys of a `Secret` stay on the server.
pub mod secret {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Refusal {
        Unset,
        Outside,
    }

    impl Refusal {
        #[must_use]
        pub fn message(self) -> String {
            "a `Secret` is encrypted on the server alone".to_owned()
        }
    }

    /// # Errors
    ///
    /// Always, since the page holds no key.
    pub fn encrypt(_: &[u8], _: &[u8]) -> Result<Vec<u8>, Refusal> {
        Err(Refusal::Outside)
    }
}
