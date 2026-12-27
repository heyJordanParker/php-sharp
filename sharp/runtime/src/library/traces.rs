//! The calls a program is in: PHP's `debug_backtrace`, `debug_print_backtrace` and what an exception keeps. A program
//! that reads the arguments of its calls keeps them as each function starts, and one that doesn't pays nothing.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use super::Function;
use super::bytes;
use super::given;
use super::int;
use crate::classes::fiber;
use crate::console;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::Words;
use crate::number;
use crate::trace;
use crate::trace::Level;
use crate::value::Key;
use crate::value::Text;

/// PHP's `DEBUG_BACKTRACE_PROVIDE_OBJECT` and `DEBUG_BACKTRACE_IGNORE_ARGS`.
const PROVIDE_OBJECT: i64 = 1;
const IGNORE_ARGS: i64 = 2;

/// The most bytes of a string argument a trace's text shows, as `zend.exception_string_param_max_len` sets.
const SHOWN: usize = 15;

pub(super) const TRACES: &[(&str, Function)] = &[
    ("debug_backtrace(int $options=, int $limit=)", |a| {
        let options = given(a, 0).map_or(PROVIDE_OBJECT, int);

        backtrace(options, given(a, 1).map_or(0, int)).map(Mixed::Array)
    }),
    ("debug_print_backtrace(int $options=, int $limit=)", |a| {
        print(given(a, 0).map_or(0, int), given(a, 1).map_or(0, int))?;

        Ok(Mixed::Null)
    }),
];

/// What one function was called with, which it keeps while it runs.
struct Kept {
    name: &'static [u8],
    /// The object a method is called on, or null.
    object: Mixed,
    /// Where its arguments start in [`Stack::arguments`], which hold them up to the next function's.
    start: usize,
}

/// What each function running on one stack keeps, the innermost last. The arguments stand in one list, so a call
/// allocates nothing.
pub(crate) struct Stack {
    functions: Vec<Kept>,
    arguments: Vec<Mixed>,
}

impl Stack {
    pub(crate) const fn new() -> Self {
        Self { functions: Vec::new(), arguments: Vec::new() }
    }

    /// Exchanges it with what the running stack keeps, as a `Fiber` is switched into or left.
    pub(crate) fn swap(&mut self) {
        KEPT.with_borrow_mut(|kept| std::mem::swap(kept, self));
    }
}

thread_local! {
    static KEPT: RefCell<Stack> = const { RefCell::new(Stack::new()) };
}

/// Keeps what the function that starts was called on, until it calls [`sharp_frame_leave`].
///
/// # Safety
///
/// `name` points at `length` bytes of a constant, and `object` holds a value with its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_frame_enter(name: *const u8, length: usize, object: Words) {
    // SAFETY: the caller's contract above.
    let name = unsafe { std::slice::from_raw_parts(name, length) };
    // SAFETY: as above.
    let object = unsafe { object.take() };
    KEPT.with_borrow_mut(|kept| {
        let start = kept.arguments.len();
        kept.functions.push(Kept { name, object, start });
    });
}

/// Keeps one more argument of the running function.
///
/// # Safety
///
/// `argument` holds a value with its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_frame_value(argument: Words) {
    // SAFETY: the caller's contract above.
    let argument = unsafe { argument.take() };
    KEPT.with_borrow_mut(|kept| kept.arguments.push(argument));
}

/// Keeps each of the arguments of the running function.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_frame_values(arguments: Array) {
    KEPT.with_borrow_mut(|kept| kept.arguments.extend(arguments.iter().map(|(_, value)| value)));
}

/// Drops the running function's arguments, to keep them again as it wrote to a parameter.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_frame_again() {
    let start = KEPT.with_borrow(|kept| kept.functions.last().map(|held| held.start));
    if let Some(start) = start {
        drop_arguments(start);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_frame_leave() {
    if let Some(left) = KEPT.with_borrow_mut(|kept| kept.functions.pop()) {
        drop_arguments(left.start);
    }
}

fn drop_arguments(start: usize) {
    // Each is dropped outside the borrow, since an object's destructor runs compiled code.
    while let Some(argument) =
        KEPT.with_borrow_mut(|kept| if kept.arguments.len() > start { kept.arguments.pop() } else { None })
    {
        drop(argument);
    }
}

/// PHP's `debug_backtrace`, as compiled code calls it. A refusal is thrown, and the result is empty.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_debug_backtrace(options: i64, limit: i64) -> Array {
    backtrace(options, limit).unwrap_or_else(|why| {
        thrown(why);

        Array::new()
    })
}

/// PHP's `debug_print_backtrace`, as compiled code calls it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_debug_print_backtrace(options: i64, limit: i64) -> bool {
    print(options, limit).unwrap_or_else(thrown);

    true
}

/// The calls a new exception of PHP's is made in, which `new` asks before the constructor runs.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_trace() -> Array {
    listed(frames(0).unwrap_or_default(), false, true)
}

/// PHP's `getTraceAsString` of what [`sharp_trace`] gave.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_trace_text(trace: ManuallyDrop<Array>) -> Text {
    let mut written = text_of_frames(&trace);
    written.extend(format!("#{} {{main}}", trace.len()).into_bytes());

    Text::new(written)
}

fn thrown((class, why): (&'static [u8], String)) {
    assert!(names::raise(&class.to_ascii_lowercase(), &why), "{why}");
}

fn backtrace(options: i64, limit: i64) -> Result<Array, (&'static [u8], String)> {
    let Some(frames) = frames(limit) else {
        return Err((b"Error", "debug_backtrace() in this code is not answered yet".to_owned()));
    };

    Ok(listed(frames, options & PROVIDE_OBJECT != 0, options & IGNORE_ARGS == 0))
}

fn print(options: i64, limit: i64) -> Result<(), (&'static [u8], String)> {
    let Some(frames) = frames(limit) else {
        return Err((b"Error", "debug_print_backtrace() in this code is not answered yet".to_owned()));
    };
    let written = text_of_frames(&listed(frames, false, options & IGNORE_ARGS == 0));
    console::write(|output| output.write_all(&written));

    Ok(())
}

struct Frame {
    function: &'static [u8],
    class: Option<&'static [u8]>,
    file: &'static [u8],
    line: u64,
    instance: bool,
    /// The object and the arguments, where the program keeps them.
    kept: Option<(Mixed, Array)>,
}

/// A function the program is in and the line it is at, with the object and the arguments it keeps.
pub(crate) type Running = (Level, Option<(Mixed, Array)>);

/// The functions running, the innermost first: those of the stack the program is on, then those of what resumed its
/// `Fiber`. `None` where the program holds no table to read them from.
pub(crate) fn running() -> Option<Vec<Running>> {
    let levels = trace::levels()?;
    let mut running: Vec<Running> = KEPT.with_borrow(|kept| {
        let mut functions = kept.functions.iter().rev().peekable();
        let mut end = kept.arguments.len();
        levels
            .into_iter()
            .map(|level| {
                let held = functions.next_if(|held| held.name == level.name).map(|held| {
                    let arguments = kept.arguments.get(held.start..end).unwrap_or_default();
                    end = held.start;

                    (held.object.clone(), Array::list(arguments.iter().cloned()))
                });

                (level, held)
            })
            .collect()
    });
    fiber::resumers(&mut running);

    Some(running)
}

/// The calls made, the last one first: each function the program is in, with the line it was called at. The outermost
/// has no caller of the program's, and is not listed. `None` where the program holds no table to read them from.
fn frames(limit: i64) -> Option<Vec<Frame>> {
    let mut running = running()?.into_iter().peekable();
    let mut frames = Vec::new();
    while let Some((Level { name, instance, .. }, kept)) = running.next() {
        let Some(&(Level { file, line, .. }, _)) = running.peek() else {
            break;
        };
        let (class, function) = match name.windows(2).position(|pair| pair == b"::") {
            Some(0) => (None, &name[2..]),
            Some(at) => (Some(&name[..at]), &name[at + 2..]),
            None => (None, name),
        };
        frames.push(Frame { function, class, file, line, instance, kept });
    }
    if limit > 0 {
        frames.truncate(limit as usize);
    }

    Some(frames)
}

fn text(bytes: &[u8]) -> Mixed {
    Mixed::String(Text::new(bytes.to_vec()))
}

fn key(name: &[u8]) -> Key {
    Key::Text(Text::new(name.to_vec()))
}

/// PHP's array of each frame, its keys in PHP's order.
fn listed(frames: Vec<Frame>, objects: bool, arguments: bool) -> Array {
    let listed = frames.into_iter().map(|frame| {
        let mut held = Array::new();
        // What one of PHP's own functions calls has no place.
        if !frame.file.is_empty() {
            held.insert(key(b"file"), text(frame.file));
            held.insert(key(b"line"), Mixed::Int(frame.line as i64));
        }
        held.insert(key(b"function"), text(frame.function));
        let (object, kept) = frame.kept.map_or((Mixed::Null, None), |(object, kept)| (object, Some(kept)));
        if let Some(class) = frame.class {
            held.insert(key(b"class"), text(class));
            if objects && frame.instance && !matches!(object, Mixed::Null) {
                held.insert(key(b"object"), object);
            }
            held.insert(key(b"type"), text(if frame.instance { b"->" } else { b"::" }));
        }
        if let Some(kept) = kept.filter(|_| arguments) {
            held.insert(key(b"args"), Mixed::Array(kept));
        }

        Mixed::Array(held)
    });

    Array::list(listed)
}

/// A line of each frame, as `zend_exceptions.c` writes it.
fn text_of_frames(frames: &Array) -> Vec<u8> {
    let mut written = Vec::new();
    for (count, (_, frame)) in frames.iter().enumerate() {
        let Mixed::Array(frame) = frame else {
            continue;
        };
        let part = |name: &[u8]| frame.get(&key(name)).map(|held| bytes(&held)).unwrap_or_default();
        written.extend(format!("#{count} ").into_bytes());
        let file = part(b"file");
        if file.is_empty() {
            written.extend(b"[internal function]: ");
        } else {
            written.extend(file);
            written.push(b'(');
            written.extend(part(b"line"));
            written.extend(b"): ");
        }
        written.extend(part(b"class"));
        written.extend(part(b"type"));
        written.extend(part(b"function"));
        written.push(b'(');
        if let Some(Mixed::Array(arguments)) = frame.get(&key(b"args")) {
            for (at, (_, argument)) in arguments.iter().enumerate() {
                if at > 0 {
                    written.extend(b", ");
                }
                write_argument(&argument, &mut written);
            }
        }
        written.extend(b")\n");
    }

    written
}

fn write_argument(argument: &Mixed, written: &mut Vec<u8>) {
    match argument {
        Mixed::Null => written.extend(b"NULL"),
        Mixed::Bool(held) => written.extend(if *held { &b"true"[..] } else { b"false" }),
        Mixed::Int(held) => written.extend(held.to_string().into_bytes()),
        Mixed::Float(held) => written.extend(number::float_text(*held, Some(14))),
        Mixed::String(held) => {
            written.push(b'\'');
            escape(&held[..held.len().min(SHOWN)], written);
            written.extend(if held.len() > SHOWN { &b"...'"[..] } else { b"'" });
        }
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) => written.extend(b"Array"),
        Mixed::Resource(resource) => written.extend(format!("Resource id #{}", resource.id()).into_bytes()),
        Mixed::Object(_) => written.extend(format!("Object({})", names::type_name(argument)).into_bytes()),
    }
}

/// `smart_str_append_escaped`.
fn escape(shown: &[u8], written: &mut Vec<u8>) {
    for &byte in shown {
        let letter = match byte {
            b'\n' => b'n',
            b'\r' => b'r',
            b'\t' => b't',
            0x0c => b'f',
            0x0b => b'v',
            0x1b => b'e',
            b'\\' => b'\\',
            32..=126 => {
                written.push(byte);
                continue;
            }
            _ => {
                written.extend(format!("\\x{byte:02X}").into_bytes());
                continue;
            }
        };
        written.extend([b'\\', letter]);
    }
}
