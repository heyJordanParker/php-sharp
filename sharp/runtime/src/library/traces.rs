//! The rows of the calls a program is in.

use std::mem::ManuallyDrop;

use super::Function;
use super::bytes;
use super::given;
use super::int;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::trace;
use crate::trace::Level;
use crate::value::Key;
use crate::value::Text;

/// PHP's `DEBUG_BACKTRACE_PROVIDE_OBJECT` and `DEBUG_BACKTRACE_IGNORE_ARGS`.
const PROVIDE_OBJECT: i64 = 1;
const IGNORE_ARGS: i64 = 2;

pub(super) const TRACES: &[(&str, Function)] = &[("debug_backtrace(int $options=, int $limit=)", |a| {
    let options = given(a, 0).map_or(PROVIDE_OBJECT, int);

    backtrace(options, given(a, 1).map_or(0, int)).map(Mixed::Array)
})];

/// PHP's `debug_backtrace`, as compiled code calls it. A refusal is thrown, and the result is empty.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_debug_backtrace(options: i64, limit: i64) -> Array {
    backtrace(options, limit).unwrap_or_else(|(class, why)| {
        assert!(names::raise(&class.to_ascii_lowercase(), &why), "{why}");

        Array::new()
    })
}

/// The calls a new exception of PHP's is made in, which `__sharpSite` asks as `new` runs it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_trace() -> Array {
    // Its first two frames are of this function and of `__sharpSite`, which no trace of PHP's lists.
    for level in trace::levels().unwrap_or_default() {
        eprintln!("LEVEL {} {}", String::from_utf8_lossy(level.name), level.line);
    }
    let frames = frames("getTrace", IGNORE_ARGS, 0).unwrap_or_default().into_iter().skip(2);

    listed(frames)
}

/// PHP's `getTraceAsString` of what [`sharp_trace`] gave.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_trace_text(trace: ManuallyDrop<Array>) -> Text {
    let mut written = Vec::new();
    let mut count = 0;
    for (_, frame) in trace.iter() {
        let Mixed::Array(frame) = frame else {
            continue;
        };
        let part = |key: &[u8]| frame.get(&Key::Text(Text::new(key.to_vec()))).map(|held| bytes(&held));
        written.extend(format!("#{count} ").into_bytes());
        written.extend(part(b"file").unwrap_or_default());
        written.push(b'(');
        written.extend(part(b"line").unwrap_or_default());
        written.extend(b"): ");
        written.extend(part(b"class").unwrap_or_default());
        written.extend(part(b"type").unwrap_or_default());
        written.extend(part(b"function").unwrap_or_default());
        written.extend(b"()\n");
        count += 1;
    }
    written.extend(format!("#{count} {{main}}").into_bytes());

    Text::new(written)
}

fn backtrace(options: i64, limit: i64) -> Result<Array, (&'static [u8], String)> {
    Ok(listed(frames("debug_backtrace", options, limit)?.into_iter()))
}

fn listed(frames: impl Iterator<Item = Frame>) -> Array {
    let listed = frames.map(|frame| {
        let mut held = Array::new();
        let mut set = |key: &[u8], value: Mixed| held.insert(Key::Text(Text::new(key.to_vec())), value);
        set(b"file", text(frame.file));
        set(b"line", Mixed::Int(frame.line as i64));
        set(b"function", text(frame.function));
        if let Some(class) = frame.class {
            set(b"class", text(class));
            set(b"type", text(if frame.instance { b"->" } else { b"::" }));
        }

        Mixed::Array(held)
    });

    Array::list(listed)
}

struct Frame {
    function: &'static [u8],
    class: Option<&'static [u8]>,
    file: &'static [u8],
    line: u64,
    instance: bool,
}

fn text(bytes: &[u8]) -> Mixed {
    Mixed::String(Text::new(bytes.to_vec()))
}

/// The calls made, the last one first: `called`, which asks, then each function it was made in.
fn frames(called: &'static str, options: i64, limit: i64) -> Result<Vec<Frame>, (&'static [u8], String)> {
    let refused = |why: &str| Err((b"Error".as_slice(), format!("{called}() {why} is not answered yet")));
    if options & IGNORE_ARGS == 0 || options & PROVIDE_OBJECT != 0 {
        return refused("with the arguments or the objects of its frames");
    }
    let Some(levels) = trace::levels() else {
        return refused("in this code");
    };
    let mut function: &'static [u8] = called.as_bytes();
    let (mut class, mut instance) = (None, false);
    let mut frames = Vec::new();
    for Level { name, file, line, instance: of_object } in levels {
        frames.push(Frame { function, class, file, line, instance });
        instance = of_object;
        (class, function) = match name.windows(2).position(|pair| pair == b"::") {
            Some(at) => (Some(&name[..at]), &name[at + 2..]),
            None => (None, name),
        };
    }
    if limit > 0 {
        frames.truncate(limit as usize);
    }

    Ok(frames)
}
