//! What the classes of ext/reflection share: how a method reads its call and gives its answer, and the public
//! properties of each of their objects.

use super::reflection_class;
use super::reflection_constant;
use super::reflection_function;
use super::reflection_parameter;
use super::reflection_property;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Text;

/// The methods of a class, each an answer to the values its call passes after the object, which `method` reads.
macro_rules! answers {
    ($methods:ident: $($written:literal $function:ident |$held:pat_param, $values:pat_param| $answer:expr;)*) => {
        $(
            unsafe extern "C" fn $function(
                _: *const std::ffi::c_void,
                arguments: *const crate::names::Words,
                count: usize,
            ) -> crate::names::Words {
                // SAFETY: a method's call passes its arguments so.
                let words = unsafe { $crate::classes::reflection::passed(arguments, count) };

                method(words, |$held, $values| $answer)
            }
        )*

        const $methods: &[(&[u8], crate::names::Call)] = &[$(($written, $function)),*];
    };
}
pub(super) use answers;

/// The words a call passes.
///
/// # Safety
///
/// `arguments` points at `count` of them, as `names::Call` says.
pub(crate) unsafe fn passed<'call>(arguments: *const Words, count: usize) -> &'call [Words] {
    if count == 0 {
        return &[];
    }

    // SAFETY: the caller's contract above.
    unsafe { std::slice::from_raw_parts(arguments, count) }
}

/// The values the words hold, each with the holder the call gave up.
pub(crate) fn taken(words: &[Words]) -> Vec<Mixed> {
    // SAFETY: a call gives one holder of each argument.
    words.iter().map(|words| unsafe { words.take() }).collect()
}

/// Throws PHP's `ReflectionException`.
pub(super) fn refuse(message: &str, code: i64) -> Words {
    let Some(exception) = names::made_coded(b"reflectionexception", message, code) else {
        panic!("{message}");
    };
    assert!(names::throw(exception), "{message}");

    Words::default()
}

pub(super) fn missing_class(class: &[u8], code: i64) -> Words {
    refuse(&format!("Class \"{}\" does not exist", String::from_utf8_lossy(class)), code)
}

pub(super) fn text(bytes: &[u8]) -> Words {
    Words::new(Mixed::String(Text::new(bytes.to_vec())))
}

pub(super) fn flag(holds: bool) -> Words {
    Words::new(Mixed::Bool(holds))
}

pub(super) fn number(number: i64) -> Words {
    Words::new(Mixed::Int(number))
}

/// The text, or PHP's `false` where there is none.
pub(super) fn text_or_false(bytes: &[u8]) -> Words {
    if bytes.is_empty() { flag(false) } else { text(bytes) }
}

/// The argument at the place as text, which is empty where the call gives none.
pub(super) fn text_at(values: &[Mixed], at: usize) -> Vec<u8> {
    values.get(at).map_or_else(Vec::new, |value| text_of(value, &mut |_| {}).to_vec())
}

/// The last part of a name, and the part before it.
pub(super) fn parts(name: &[u8]) -> (&[u8], &[u8]) {
    match name.iter().rposition(|&byte| byte == b'\\') {
        Some(at) => (&name[at + 1..], &name[..at]),
        None => (name, b""),
    }
}

/// The value of an object's `name` or `class`, which PHP declares public and read-only, or none for another property or
/// object.
pub(crate) fn property(object: &Reference, name: &[u8]) -> Option<Mixed> {
    if name != b"name" && name != b"class" {
        return None;
    }
    let (held, class) = reflection_class::named(object)
        .map(|held| (held, None))
        .or_else(|| reflection_function::named(object))
        .or_else(|| reflection_parameter::named(object))
        .or_else(|| reflection_property::named(object))
        .or_else(|| reflection_constant::named(object))?;
    let held = if name == b"name" { held } else { class? };

    Some(Mixed::String(Text::new(held)))
}
