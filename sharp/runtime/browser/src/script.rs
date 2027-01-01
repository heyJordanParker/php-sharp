//! What a page takes from JavaScript: the packages its app lists, and the values they give.
//!
//! A value crosses as bytes, a tag and what it holds. What only JavaScript can hold, as an object with methods, stays
//! in a table of the browser's, and crosses as its number there. A [`Resource`] holds the number, and gives it up as
//! its last holder goes.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use crate::json;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names::Words;
use crate::resource::Resource;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Slot;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Gets `name` of a value, or calls it with what is given. How says which: see [`Reach`]. Gives how many bytes what
    /// it gave takes, for `read`.
    fn reach(target: u32, name: *const u8, name_length: usize, given: *const u8, length: usize, how: u32) -> usize;
    fn read(into: *mut u8);
}

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const NUMBER: u8 = 3;
const TEXT: u8 = 4;
const LIST: u8 = 5;
const OBJECT: u8 = 6;
const HELD: u8 = 7;
/// A day, and a moment, as their texts.
const DAY: u8 = 8;
const MOMENT: u8 = 9;
/// What a call threw, as a text.
const THROWN: u8 = 10;

thread_local! {
    /// What the last reach threw, until the program asks.
    static THREW: RefCell<Option<Text>> = const { RefCell::new(None) };
}

/// The classes whose objects cross as a value of JavaScript's own.
const VALUE_CLASS: &[u8] = b"Sharp\\Web\\JsValue";
const DAY_CLASS: &[u8] = b"Sharp\\Time\\Date";
const MOMENT_CLASS: &[u8] = b"Sharp\\Time\\Instant";

/// An object of [`VALUE_CLASS`], as compiled code lays it out.
#[repr(C)]
struct Value {
    header: [u32; 4],
    held: Slot,
}

/// Writes the value as it crosses. What can't cross, as a function in a list, is null.
pub fn written(value: &Mixed, out: &mut Vec<u8>) {
    match value {
        Mixed::Null => out.push(NULL),
        Mixed::Bool(on) => out.push(if *on { TRUE } else { FALSE }),
        Mixed::Int(number) => write_number(*number as f64, out),
        Mixed::Float(number) => write_number(*number, out),
        Mixed::String(text) => write_text(TEXT, text, out),
        Mixed::Resource(held) => {
            out.push(HELD);
            out.extend_from_slice(&held.number().to_le_bytes());
        }
        Mixed::Array(array) => {
            out.push(LIST);
            out.extend_from_slice(&(array.len() as u32).to_le_bytes());
            for (_, value) in array.entries() {
                written(&value, out);
            }
        }
        Mixed::Set(table) => {
            out.push(LIST);
            out.extend_from_slice(&(table.len() as u32).to_le_bytes());
            for (_, slot) in table.iter() {
                written(&crate::mixed::borrowed(slot), out);
            }
        }
        Mixed::Map(table) => {
            out.push(OBJECT);
            out.extend_from_slice(&(table.len() as u32).to_le_bytes());
            for (key, slot) in table.iter() {
                write_key(&key, out);
                written(&crate::mixed::borrowed(slot), out);
            }
        }
        Mixed::Object(object) => {
            let class = object.class_value();
            match class.as_deref() {
                Some(VALUE_CLASS) => {
                    // SAFETY: the object is of the class whose fields these are.
                    let held = unsafe { &(*object.object().cast::<Value>()).held };
                    written(&crate::mixed::borrowed(held), out);
                }
                Some(class @ (DAY_CLASS | MOMENT_CLASS)) => match json::json_stored(value) {
                    Ok(Mixed::String(text)) => write_text(if class == DAY_CLASS { DAY } else { MOMENT }, &text, out),
                    _ => out.push(NULL),
                },
                _ => match json::parts(object) {
                    Some(json::Parts::Value(value)) => written(&value, out),
                    Some(json::Parts::Fields(fields)) => {
                        out.push(OBJECT);
                        out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
                        for (name, value) in fields {
                            write_bytes(name, out);
                            written(&value, out);
                        }
                    }
                    None => out.push(NULL),
                },
            }
        }
    }
}

fn write_number(number: f64, out: &mut Vec<u8>) {
    out.push(NUMBER);
    out.extend_from_slice(&number.to_le_bytes());
}

fn write_text(tag: u8, text: &[u8], out: &mut Vec<u8>) {
    out.push(tag);
    write_bytes(text, out);
}

fn write_bytes(text: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text);
}

fn write_key(key: &Key, out: &mut Vec<u8>) {
    match key {
        Key::Text(text) => write_bytes(text, out),
        Key::Word(word) => write_bytes(itoa::Buffer::new().format(*word).as_bytes(), out),
        Key::Object(_) => write_bytes(b"", out),
    }
}

/// The values the browser wrote, each read once from the first on.
struct Reader<'bytes>(&'bytes [u8]);

impl<'bytes> Reader<'bytes> {
    fn take(&mut self, count: usize) -> &'bytes [u8] {
        let (taken, left) = self.0.split_at(count);
        self.0 = left;

        taken
    }

    fn count(&mut self) -> u32 {
        self.take(4).iter().rev().fold(0, |count, byte| count << 8 | u32::from(*byte))
    }

    fn text(&mut self) -> Text {
        let length = self.count() as usize;

        Text::new(self.take(length).to_vec())
    }

    fn value(&mut self) -> Mixed {
        match self.take(1)[0] {
            FALSE => Mixed::Bool(false),
            TRUE => Mixed::Bool(true),
            NUMBER => {
                let number = self.take(8).iter().rev().fold(0, |bits, byte| bits << 8 | u64::from(*byte));
                let number = f64::from_bits(number);
                // A whole number is an `int`, as in JSON.
                if number as i64 as f64 == number { Mixed::Int(number as i64) } else { Mixed::Float(number) }
            }
            TEXT => Mixed::String(self.text()),
            LIST => {
                let mut list = Array::new();
                for _ in 0..self.count() {
                    list.push(self.value());
                }

                Mixed::Array(list)
            }
            OBJECT => {
                let mut map = Keyed::of_mixed();
                for _ in 0..self.count() {
                    let name = self.text();
                    map.put(Key::Text(name), self.value().into_slot());
                }

                Mixed::Map(map)
            }
            THROWN => {
                let told = self.text();
                THREW.set(Some(told));

                Mixed::Null
            }
            HELD => Mixed::Resource(Resource::new(self.count())),
            _ => Mixed::Null,
        }
    }
}

/// The value the browser keeps for `read`, in so many bytes.
fn taken(length: usize) -> Mixed {
    let mut bytes = Vec::with_capacity(length);
    // SAFETY: the browser writes the bytes it counted.
    unsafe {
        read(bytes.as_mut_ptr());
        bytes.set_len(length);
    }

    Reader(&bytes).value()
}

/// Gets `name` of the value `target`, or calls it with the list `given`, as `how` says: see `reach` of packages.js.
///
/// # Safety
///
/// Both slots hold a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_js_reach(
    target: *const Slot,
    name: ManuallyDrop<Text>,
    given: *const Slot,
    how: i64,
) -> Words {
    // SAFETY: the caller's contract above.
    let (target, given) = unsafe { (crate::mixed::borrowed(&*target), crate::mixed::borrowed(&*given)) };
    let number = match &*target {
        Mixed::Resource(held) => held.number(),
        _ => 0,
    };
    let mut bytes = Vec::new();
    written(&given, &mut bytes);
    // SAFETY: the browser reads both before the call returns.
    let length = unsafe { reach(number, name.as_ptr(), name.len(), bytes.as_ptr(), bytes.len(), how as u32) };

    Words::new(taken(length))
}

/// What the last [`sharp_js_reach`] threw, or nothing.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_threw() -> Text {
    THREW.take().unwrap_or_else(|| Text::new(Vec::new()))
}
