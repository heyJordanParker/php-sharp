//! The rows of the calls a program is in.

use super::Function;
use super::Given;
use super::given;
use super::int;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::trace;
use crate::trace::Level;
use crate::value::Key;
use crate::value::Text;

/// PHP's `DEBUG_BACKTRACE_PROVIDE_OBJECT` and `DEBUG_BACKTRACE_IGNORE_ARGS`.
const PROVIDE_OBJECT: i64 = 1;
const IGNORE_ARGS: i64 = 2;

pub(super) const TRACES: &[(&str, Function)] = &[("debug_backtrace(int $options=, int $limit=)", |a| {
    let options = given(a, 0).map_or(PROVIDE_OBJECT, int);
    let frames = frames("debug_backtrace", options, given(a, 1).map_or(0, int))?;
    let listed = frames.into_iter().map(|frame| {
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

    Ok(Mixed::Array(Array::list(listed)))
})];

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
