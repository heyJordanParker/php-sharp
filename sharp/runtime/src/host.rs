//! The functions the process that loads a compiled program gives it.
//!
//! A program loaded as a library by a process with no runtime of its own calls the functions that process declares
//! through [`sharp_declare_host`]. Such a function takes and gives the few kinds of value a C caller can hold.

use std::ffi::c_void;
use std::mem::ManuallyDrop;

use crate::mixed::Mixed;
use crate::names::Words;
use crate::value::Text;

/// The value of a kind, whose word and bytes a host function reads.
pub const NOTHING: u64 = 0;
pub const BOOLEAN: u64 = 1;
pub const INTEGER: u64 = 2;
pub const STRING: u64 = 3;

/// A value a host function takes or gives: its kind, the word of a bool or an int, and the bytes of a string, which
/// the function that gave them keeps until its next call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Value {
    pub kind: u64,
    pub word: i64,
    pub bytes: *const u8,
    pub length: usize,
}

impl Value {
    const NOTHING: Self = Self { kind: NOTHING, word: 0, bytes: std::ptr::null(), length: 0 };
}

/// A function of the process that loaded the program, which reads its `count` arguments and writes its result.
pub type Host = unsafe extern "C" fn(context: *const c_void, arguments: *const Value, count: usize, result: *mut Value);

/// What a declared host function runs with.
struct Declared {
    host: Host,
    context: *const c_void,
}

/// Declares a function of the process that loaded the program, which the program's `[Import]` of the name calls.
///
/// # Safety
///
/// `name` points at `length` bytes, and `host` reads only what its arguments point at until it returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_declare_host(name: *const u8, length: usize, host: Host, context: *const c_void) {
    // SAFETY: the caller's contract above.
    let name = unsafe { std::slice::from_raw_parts(name, length) };
    let declared = Box::leak(Box::new(Declared { host, context }));

    crate::names::declare_function(name, run, std::ptr::from_ref::<Declared>(declared).cast());
}

unsafe extern "C" fn run(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: `sharp_declare_host` gave the context, which is never freed.
    let declared = unsafe { &*context.cast::<Declared>() };
    let given: Vec<Mixed> = (0..count)
        .map(|at| {
            // SAFETY: the caller gives `count` values.
            let place = unsafe { arguments.add(at) };
            // SAFETY: and one holder of each.
            let words = unsafe { place.read() };
            // SAFETY: the words are the one holder's.
            unsafe { words.take() }
        })
        .collect();
    let values: Vec<Value> = given.iter().map(value).collect();
    let mut result = Value::NOTHING;
    // SAFETY: `values` holds `count` values whose bytes `given` keeps, and `result` is one value.
    unsafe { (declared.host)(declared.context, values.as_ptr(), count, &raw mut result) };

    Words::new(match result.kind {
        BOOLEAN => Mixed::Bool(result.word != 0),
        INTEGER => Mixed::Int(result.word),
        // SAFETY: the host gives `length` bytes at `bytes` for a string.
        STRING => Mixed::String(Text::of(unsafe { std::slice::from_raw_parts(result.bytes, result.length) })),
        _ => Mixed::Null,
    })
}

fn value(given: &Mixed) -> Value {
    match given {
        Mixed::Bool(held) => Value { kind: BOOLEAN, word: i64::from(*held), ..Value::NOTHING },
        Mixed::Int(held) => Value { kind: INTEGER, word: *held, ..Value::NOTHING },
        Mixed::String(held) => Value { kind: STRING, bytes: held.as_ptr(), length: held.len(), ..Value::NOTHING },
        _ => Value::NOTHING,
    }
}

/// What the host answers to the function `name` called with `arguments`.
fn answer(name: &[u8], arguments: Vec<Mixed>) -> Mixed {
    let given: Vec<Words> = arguments.into_iter().map(Words::new).collect();
    // SAFETY: `call_function` gives back words `Words::new` or a declared function made, whose one holder this takes.
    unsafe { crate::names::call_function(name, &given).take() }
}

fn integer(answered: Mixed) -> i64 {
    match answered {
        Mixed::Int(held) => held,
        Mixed::Bool(held) => i64::from(held),
        _ => 0,
    }
}

/// What a check asks the build about the program it checks.
///
/// Each is the function of that name the host declared, as a program's own `[Import]` of it would call.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_classes() -> i64 {
    integer(answer(b"sharp_analysis_classes", Vec::new()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_methods(owner: i64) -> i64 {
    integer(answer(b"sharp_analysis_methods", vec![Mixed::Int(owner)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_method(owner: i64, at: i64) -> i64 {
    integer(answer(b"sharp_analysis_method", vec![Mixed::Int(owner), Mixed::Int(at)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_name(handle: i64) -> Text {
    text_of(answer(b"sharp_analysis_name", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_file(handle: i64) -> Text {
    text_of(answer(b"sharp_analysis_file", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_start(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_start", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_end(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_end", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_has_attribute(handle: i64, name: ManuallyDrop<Text>) -> bool {
    integer(answer(b"sharp_analysis_has_attribute", vec![Mixed::Int(handle), Mixed::String((*name).clone())])) != 0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_return_type(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_return_type", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_parameters(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_parameters", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_parameter_type(handle: i64, at: i64) -> i64 {
    integer(answer(b"sharp_analysis_parameter_type", vec![Mixed::Int(handle), Mixed::Int(at)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_type_kind(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_type_kind", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_type_text(handle: i64) -> Text {
    text_of(answer(b"sharp_analysis_type_text", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_type_count(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_type_count", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_type_at(handle: i64, at: i64) -> i64 {
    integer(answer(b"sharp_analysis_type_at", vec![Mixed::Int(handle), Mixed::Int(at)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_type_returns(handle: i64) -> i64 {
    integer(answer(b"sharp_analysis_type_returns", vec![Mixed::Int(handle)]))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_analysis_report(text: ManuallyDrop<Text>) -> i64 {
    integer(answer(b"sharp_analysis_report", vec![Mixed::String((*text).clone())]))
}

fn text_of(answered: Mixed) -> Text {
    match answered {
        Mixed::String(held) => held,
        _ => Text::of(b""),
    }
}
