//! Zend/zend_attributes.c's `SensitiveParameterValue`, which holds a value a trace must not write.

use std::ffi::c_void;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::mixed::Mixed;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Held {
    value: Mixed,
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"SensitiveParameterValue",
    table: &TABLE,
    make: construct,
    methods: &[(b"getValue", get_value)],
    statics: &[],
};

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let value = taken(unsafe { passed(arguments, count) }).into_iter().next().unwrap_or(Mixed::Null);

    Words::new(Mixed::Object(Reference::built_in(&TABLE, Held { value })))
}

unsafe extern "C" fn get_value(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some(Mixed::Object(object)) = values.first() else {
        panic!("a method of SensitiveParameterValue runs on its object");
    };
    let Some(held) = object.held_by::<Held>(&TABLE) else {
        panic!("a method of SensitiveParameterValue runs on its object");
    };

    Words::new(held.value.clone())
}
