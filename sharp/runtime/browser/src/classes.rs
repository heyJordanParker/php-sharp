//! PHP's own classes, which no page makes an object of.

pub mod date_time {
    use std::cmp::Ordering;

    use crate::mixed::Array;
    use crate::value::Reference;

    pub fn compared(_: &Reference, _: &Reference) -> Option<Ordering> {
        None
    }

    pub fn array(_: &Reference) -> Option<Array> {
        None
    }
}

pub mod std_class {
    use crate::mixed::Array;
    use crate::mixed::Mixed;
    use crate::value::Reference;

    pub fn properties(_: &Reference) -> Option<Array> {
        None
    }

    pub fn to_array(_: &Mixed) -> Array {
        Array::new()
    }

    pub fn to_object(value: &Mixed) -> Mixed {
        value.clone()
    }
}

pub mod weak_map {
    /// Tells the maps that hold the object of the number as a key that it is gone.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_weak_freed(_: u32) {}
}
