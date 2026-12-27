//! PHP's `extract` and `compact` as compiled code calls them: it passes the variables of the method that calls, and
//! takes back what each one holds.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::names;
use crate::names::Words;
use crate::value::Key;
use crate::value::Slot;
use crate::value::Text;

const OVERWRITE: i64 = 0;
const SKIP: i64 = 1;
const PREFIX_SAME: i64 = 2;
const PREFIX_ALL: i64 = 3;
const PREFIX_INVALID: i64 = 4;
const PREFIX_IF_EXISTS: i64 = 5;
const IF_EXISTS: i64 = 6;
/// `EXTR_REFS`, which binds each variable to its entry by reference.
const REFS: i64 = 0x100;

/// Adds the variable to the array of those that hold something, where it does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_held(mut held: Array, name: Text, word: u64, tag: u64) -> Array {
    let words = Words::from_slot([word, tag]);
    if words.is_written() {
        // SAFETY: the words are the one holder passed to this call.
        held.insert(key_of(&name), unsafe { words.take() });
    } else {
        held.remove(&key_of(&name));
    }

    held
}

fn may_name(name: &[u8]) -> bool {
    let letter = |byte: u8| byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80;

    name.first().copied().is_some_and(letter) && name.iter().all(|&byte| letter(byte) || byte.is_ascii_digit())
}

/// What PHP's `extract` writes: each value under the name of the variable it goes to.
///
/// # Panics
///
/// Panics for flags that no `extract` here takes and for a key that names `$this` where the program has no compiled
/// `Error`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_extract(
    data: ManuallyDrop<Array>,
    held: ManuallyDrop<Array>,
    flags: i64,
    prefix: ManuallyDrop<Text>,
) -> Array {
    let mut written = Array::new();
    if flags & REFS != 0 || !(OVERWRITE..=IF_EXISTS).contains(&flags) {
        let message = format!("extract() with the flags {flags} is not answered yet");
        assert!(names::raise(b"error", &message), "{message}");
        return written;
    }
    for (key, value) in data.iter() {
        let (name, numbered) = match &key {
            Key::Text(name) => (name.to_vec(), false),
            Key::Word(number) => (number.to_string().into_bytes(), true),
        };
        let exists = !numbered && held.get(&key).is_some();
        let prefixed = || [&**prefix, b"_", &name].concat();
        let target = match flags {
            _ if numbered && !matches!(flags, PREFIX_ALL | PREFIX_INVALID) => None,
            SKIP => (!exists).then(|| name.clone()),
            IF_EXISTS => exists.then(|| name.clone()),
            PREFIX_SAME if exists || name == b"this" => Some(prefixed()),
            PREFIX_ALL => Some(prefixed()),
            PREFIX_INVALID if numbered || !may_name(&name) => Some(prefixed()),
            PREFIX_IF_EXISTS => exists.then(prefixed),
            _ => Some(name.clone()),
        };
        let Some(target) = target.filter(|target| may_name(target) && target != b"GLOBALS") else {
            continue;
        };
        if target == b"this" {
            let message = "Cannot re-assign $this";
            assert!(names::raise(b"error", message), "{message}");
            break;
        }
        written.insert(key_of(&Text::new(target)), value);
    }

    written
}

/// The name a variable variable names, as text.
fn name_of(name: &Mixed) -> Text {
    Text::new(crate::mixed::text_of(name, &mut |_| {}))
}

/// What writing a variable variable writes: the value under the name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_named(name_word: u64, name_tag: u64, word: u64, tag: u64) -> Array {
    let name = name_of(&Mixed::of_slot(&[name_word, name_tag]));
    let mut written = Array::new();
    written.insert(key_of(&name), Mixed::of_slot(&[word, tag]));

    written
}

/// A read of a variable variable among those that hold something, with PHP's warning where none has the name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_named_variable(held: Array, word: u64, tag: u64, file: Text, line: i64) -> Words {
    let name = name_of(&Mixed::of_slot(&[word, tag]));
    if let Some(value) = held.get(&key_of(&name)) {
        return Words::new(value);
    }
    let message = format!("Undefined variable ${}", String::from_utf8_lossy(&name));
    names::calling_at(&file, line, b"", b"", || names::warn(&message));

    Words::new(Mixed::Null)
}

/// What the variable holds after an `extract` that writes `written`: its value there, or what it held.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_extract_into(written: ManuallyDrop<Array>, name: Text, word: u64, tag: u64) -> Words {
    match written.get(&key_of(&name)) {
        Some(value) => {
            // The call owns what the variable held, which the new value takes the place of.
            let old = Words::from_slot([word, tag]);
            if old.is_written() {
                // SAFETY: the words are the one holder passed to this call.
                drop(unsafe { old.take() });
            }
            Words::new(value)
        }
        None => Words::from_slot([word, tag]),
    }
}

/// PHP's `compact` of the names, each a name or an array of names, with its warning for one that no variable has and for
/// a value that names nothing.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_compact(held: Array, named: Array, file: Text, line: i64) -> Array {
    let warn = |message: String| names::calling_at(&file, line, b"", b"", || names::warn(&message));
    let mut found = Array::new();
    for (position, (_, argument)) in named.iter().enumerate() {
        let mut waiting = vec![argument];
        while let Some(value) = waiting.pop() {
            match value {
                Mixed::String(name) => match held.get(&key_of(&name)) {
                    Some(value) => found.insert(key_of(&name), value),
                    None => warn(format!("compact(): Undefined variable ${}", String::from_utf8_lossy(&name))),
                },
                Mixed::Array(inner) => {
                    let from = waiting.len();
                    waiting.extend(inner.iter().map(|(_, value)| value));
                    waiting[from..].reverse();
                }
                value => warn(format!(
                    "compact(): Argument #{} must be string or array of strings, {} given",
                    position + 1,
                    names::type_name(&value)
                )),
            }
        }
    }

    found
}

/// What a call passes to a function that reads its arguments.
struct Said {
    name: Vec<u8>,
    count: i64,
    extra: Vec<Mixed>,
}

thread_local! {
    /// What the last such call said, which the function it enters takes.
    static SAID: RefCell<Option<Said>> = const { RefCell::new(None) };
    /// The arguments a call by name gives past what its function takes.
    static OVER: RefCell<Vec<Mixed>> = const { RefCell::new(Vec::new()) };
}

/// Says, before a call of the name, how many arguments it passes and which of them no parameter takes.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_passed(name: Text, count: i64, extra: Array) -> bool {
    let mut extra: Vec<Mixed> = extra.iter().map(|(_, value)| value).collect();
    let over = OVER.take();
    let count = count + i64::try_from(over.len()).unwrap_or(0);
    extra.extend(over);
    SAID.set(Some(Said { name: name.to_vec(), count, extra }));

    false
}

/// Says what a call that spreads `arguments` passes to a function of the name with `declared` parameters.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_passed_spread(name: ManuallyDrop<Text>, arguments: &Words, declared: i64) -> bool {
    let Mixed::Array(arguments) = arguments.value() else {
        return false;
    };
    let declared = usize::try_from(declared).unwrap_or(0);
    let extra = arguments.iter().enumerate().skip(declared);
    let extra = extra.filter(|(_, (key, _))| matches!(key, Key::Word(_))).map(|(_, (_, value))| value).collect();
    let count = i64::try_from(arguments.len()).unwrap_or(i64::MAX);
    SAID.set(Some(Said { name: name.to_vec(), count, extra }));

    false
}

/// Keeps the arguments past the `total` that a call by name gives its function.
///
/// # Safety
///
/// `arguments` holds `count` values of any type, each of which keeps its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_passed_over(arguments: *const Slot, count: i64, total: i64) {
    let over = (total..count)
        .filter_map(|at| usize::try_from(at).ok())
        .map(|at| {
            // SAFETY: the caller's contract above, and `at` is below `count`.
            let argument = unsafe { arguments.add(at) };
            // SAFETY: the caller's contract above.
            Mixed::of_slot(unsafe { &*argument })
        })
        .collect();
    OVER.set(over);
}

/// What a function of the name was passed, as it starts: the count, then each argument past its parameters. A call that
/// said nothing passed each of the `declared` parameters.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_passed_take(name: Text, declared: i64) -> Array {
    let said = SAID.with_borrow_mut(|said| said.take_if(|said| *said.name == *name));
    let (count, extra) = said.map_or((declared, Vec::new()), |said| (said.count, said.extra));
    let mut passed = vec![Mixed::Int(count)];
    passed.extend(extra);

    Array::list(passed)
}

/// PHP's `func_get_args`: the parameters the call reached, then what it passed past them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_func_get_args(passed: Array, fixed: Array, variadic: Array) -> Array {
    let mut passed = passed.iter().map(|(_, value)| value);
    let count = match passed.next() {
        Some(Mixed::Int(count)) => usize::try_from(count).unwrap_or(0),
        _ => 0,
    };
    let mut found: Vec<Mixed> = fixed.iter().map(|(_, value)| value).take(count).collect();
    if count > fixed.len() {
        if !variadic.is_empty() {
            found.extend(variadic.iter().map(|(_, value)| value));
        } else {
            found.extend(passed);
        }
    }

    Array::list(found)
}

/// PHP's `func_get_arg`, with its `ValueError` for a position that no argument has.
///
/// # Panics
///
/// Panics where the program has no compiled `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_func_get_arg(arguments: ManuallyDrop<Array>, position: i64) -> Words {
    let found = usize::try_from(position).ok().and_then(|at| arguments.value_from(at));
    if let Some((_, value)) = found {
        return Words::new(value);
    }
    let message = if position < 0 {
        "func_get_arg(): Argument #1 ($position) must be greater than or equal to 0"
    } else {
        "func_get_arg(): Argument #1 ($position) must be less than the number of the arguments passed to the currently \
         executed function"
    };
    assert!(names::raise(b"ValueError", message), "{message}");

    Words::new(Mixed::Null)
}
