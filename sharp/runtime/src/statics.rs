//! What a request's PHP texts keep between calls.
//!
//! Each `static` declaration has one shared value. Each global has one value, which the frame that runs borrows from
//! the table and gives back before any other code runs.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStringExt;
use std::sync::OnceLock;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::names::Words;
use crate::names::type_name;
use crate::shared::Shared;
use crate::value::Key;
use crate::value::Text;
use crate::value::no_object_key;

thread_local! {
    static HELD: RefCell<HashMap<Vec<u8>, Shared>> = RefCell::default();
    /// The place of each global's name, which lasts as long as the code that was written with it.
    static PLACES: RefCell<HashMap<Vec<u8>, usize>> = RefCell::default();
    static GLOBALS: RefCell<Vec<Global>> = RefCell::default();
    static IN_FUNCTION: Cell<bool> = const { Cell::new(true) };
}

/// Where the table has a global's value.
#[derive(Default)]
enum Global {
    /// No frame and no text has given it one.
    #[default]
    None,
    /// The frame that runs has it.
    Lent,
    Held(Mixed),
}

/// The place of `$GLOBALS`, the array of every global, which a frame borrows and gives back as one value.
pub const ALL: usize = usize::MAX;

/// The place of the global of the name, which the code that names it is written with.
#[must_use]
pub fn place(name: &[u8]) -> usize {
    if name == b"GLOBALS" {
        return ALL;
    }
    PLACES.with_borrow_mut(|places| {
        let next = places.len();
        *places.entry(name.to_vec()).or_insert(next)
    })
}

/// Takes the global's value out of the table, or nothing where a frame has it or none gave it one.
#[must_use]
pub fn borrow(place: usize) -> Option<Mixed> {
    if place == ALL {
        return borrow_all().map(Mixed::Array);
    }
    GLOBALS.with_borrow_mut(|globals| {
        if globals.len() <= place {
            globals.resize_with(place + 1, Global::default);
        }
        match std::mem::replace(&mut globals[place], Global::Lent) {
            Global::Held(value) => Some(value),
            Global::None | Global::Lent => None,
        }
    })
}

/// Puts back a global a frame borrowed. It does nothing for one already in the table.
pub fn give_back(place: usize, value: impl FnOnce() -> Mixed) {
    if place == ALL {
        if let Mixed::Array(array) = value() {
            give_back_all(&array);
        }
        return;
    }
    GLOBALS.with_borrow_mut(|globals| {
        if let Some(global @ Global::Lent) = globals.get_mut(place) {
            *global = Global::Held(value());
        }
    });
}

/// Every global as `$GLOBALS` has it, taken out of the table so that a write to the array copies nothing. It gives
/// nothing to a frame that has them already.
fn borrow_all() -> Option<Array> {
    if GLOBALS.with_borrow(|globals| globals.iter().any(|global| matches!(global, Global::Lent))) {
        return None;
    }
    let names = PLACES.with_borrow(|places| {
        let mut names: Vec<_> = places.iter().map(|(name, &place)| (place, name.clone())).collect();
        names.sort_unstable();
        names
    });
    let mut all = Array::new();
    for (place, name) in names {
        if let Some(value) = borrow(place) {
            all.insert(key_of(&Text::new(name)), value);
        }
    }

    Some(all)
}

/// Makes the globals those of the array, since one it has no entry for was unset.
fn give_back_all(all: &Array) {
    GLOBALS.with_borrow_mut(|globals| {
        for global in globals.iter_mut().filter(|global| matches!(global, Global::Lent | Global::Held(_))) {
            *global = Global::None;
        }
    });
    for (key, value) in all.iter() {
        let name = match key {
            Key::Word(word) => word.to_string().into_bytes(),
            Key::Text(text) => text.to_vec(),
            Key::Object(_) => no_object_key(),
        };
        // A key may be `GLOBALS` itself, which names no global.
        let place = place(&name);
        if place != ALL {
            GLOBALS.with_borrow_mut(|globals| {
                if globals.len() <= place {
                    globals.resize_with(place + 1, Global::default);
                }
                globals[place] = Global::Held(value);
            });
        }
    }
}

/// Says whether a text now runs with a function's variables, whose top level holds no globals, and gives what was
/// said before. Compiled code runs a text so, unless it says the text is the script.
#[must_use]
pub fn in_function(value: bool) -> bool {
    IN_FUNCTION.replace(value)
}

/// Whether the text that runs has a function's variables.
#[must_use]
pub fn runs_in_function() -> bool {
    IN_FUNCTION.get()
}

/// What a program calls before it runs a PHP script, whose top-level variables are then its globals. It gives whether
/// it was said already.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_script_scope() -> bool {
    !IN_FUNCTION.replace(false)
}

/// The value of the declaration the key names, once a call has given it one.
#[must_use]
pub fn found(key: &[u8]) -> Option<Shared> {
    HELD.with_borrow(|held| held.get(key).cloned())
}

pub fn keep(key: Vec<u8>, value: Shared) {
    HELD.with_borrow_mut(|held| held.insert(key, value));
}

/// Gives what a superglobal of a name starts as for the web request the thread answers, and `None` outside one or for
/// a name a request gives nothing.
static OF_REQUEST: OnceLock<OfRequest> = OnceLock::new();

pub type OfRequest = fn(&[u8]) -> Option<Mixed>;

/// What a web program calls before it serves, so that its superglobals hold each request's values.
pub fn answer_superglobals(of_request: OfRequest) {
    let _ = OF_REQUEST.set(of_request);
}

/// What a superglobal of the name holds for the request, made by the first code that names it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_superglobal(name: ManuallyDrop<Text>) -> Shared {
    found(&name).unwrap_or_else(|| {
        let first = OF_REQUEST.get().and_then(|of_request| of_request(&name)).unwrap_or_else(|| first_of(&name));
        let shared = Shared::new(first);
        keep(name.to_vec(), shared.clone());

        shared
    })
}

/// The names `Sharp.Interop.Superglobal` gives, which PHP writes after a `$`.
const SUPERGLOBALS: [&[u8]; 8] =
    [b"_SERVER", b"_GET", b"_POST", b"_FILES", b"_REQUEST", b"_COOKIE", b"_ENV", b"_SESSION"];

fn superglobal(name: &[u8]) -> Option<Shared> {
    SUPERGLOBALS.contains(&name).then(|| sharp_superglobal(ManuallyDrop::new(Text::new([b"$", name].concat()))))
}

/// What a global of the name holds, which stays where it is.
fn global(name: &[u8]) -> Mixed {
    if let Some(held) = superglobal(name) {
        return held.get();
    }
    let place = place(name);

    GLOBALS.with_borrow(|globals| match globals.get(place) {
        Some(Global::Held(value)) => value.clone(),
        _ => Mixed::Null,
    })
}

/// Gives the global of the name the value, as its script's first statement would.
pub fn set_global(name: &[u8], value: Mixed) {
    if let Some(held) = superglobal(name) {
        return held.set(value);
    }
    let place = place(name);
    GLOBALS.with_borrow_mut(|globals| {
        if globals.len() <= place {
            globals.resize_with(place + 1, Global::default);
        }
        globals[place] = Global::Held(value);
    });
}

/// What `Internal.readGlobal(name)` gives.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_read_global(name: ManuallyDrop<Text>) -> Words {
    Words::new(global(&name))
}

/// What `Internal.readGlobal(name, key)` gives: the element of the global at the key, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_read_global_element(name: ManuallyDrop<Text>, key: ManuallyDrop<Text>) -> Words {
    let element = match global(&name).received() {
        Mixed::Array(array) => array.get(&key_of(&key)),
        _ => None,
    };

    Words::new(element.unwrap_or(Mixed::Null))
}

/// What `Internal.writeGlobal(name, value)` calls. It gives why it failed, which nothing does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_write_global(name: ManuallyDrop<Text>, value: &Words) -> Text {
    set_global(&name, value.value());

    Text::new(Vec::new())
}

/// What `Internal.writeGlobal(name, value, key)` calls: PHP's `$GLOBALS[name][key] = value`. It gives why the global
/// takes no element, or nothing.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_write_global_element(name: ManuallyDrop<Text>, value: &Words, key: ManuallyDrop<Text>) -> Text {
    let mut array = match global(&name).received() {
        Mixed::Null => Array::new(),
        Mixed::Array(array) => array,
        other => {
            let name = String::from_utf8_lossy(&name);
            let message = format!("PhpGlobals.write: ${name} holds {}, not an array", type_name(&other));

            return Text::new(message.into_bytes());
        }
    };
    array.insert(key_of(&key), value.value());
    set_global(&name, Mixed::Array(array));

    Text::new(Vec::new())
}

/// What a superglobal starts as where no web request gives it.
fn first_of(name: &[u8]) -> Mixed {
    let text = |bytes: Vec<u8>| Mixed::String(Text::new(bytes));
    let mut held = Array::new();
    // `$_SESSION` is not there before a session starts.
    if name == b"$_SESSION" {
        return Mixed::Null;
    }
    if name == b"$_SERVER" || name == b"$_ENV" {
        for (key, value) in std::env::vars_os() {
            held.insert(key_of(&Text::new(key.into_vec())), text(value.into_vec()));
        }
    }
    if name == b"$_SERVER" {
        let arguments = crate::builtin::arguments();
        let program = arguments.first().cloned().unwrap_or_default();
        for key in [b"PHP_SELF".as_slice(), b"SCRIPT_NAME", b"SCRIPT_FILENAME"] {
            held.insert(Key::Text(Text::of(key)), text(program.clone()));
        }
        let mut all = Array::new();
        for argument in arguments {
            all.push(text(argument.clone()));
        }
        let count = i64::try_from(arguments.len()).unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let seconds = i64::try_from(now.as_secs()).unwrap_or_default();
        held.insert(Key::Text(Text::new(b"argv".to_vec())), Mixed::Array(all));
        held.insert(Key::Text(Text::new(b"argc".to_vec())), Mixed::Int(count));
        held.insert(Key::Text(Text::new(b"REQUEST_TIME".to_vec())), Mixed::Int(seconds));
        held.insert(Key::Text(Text::new(b"REQUEST_TIME_FLOAT".to_vec())), Mixed::Float(now.as_secs_f64()));
    }

    Mixed::Array(held)
}

/// The values the statics and globals of one request hold. The places of the globals' names are the code's.
pub struct Statics {
    /// None for a request with neither, which most are.
    tables: Option<Box<Tables>>,
    in_function: bool,
}

type Tables = (HashMap<Vec<u8>, Shared>, Vec<Global>);

fn is_empty() -> bool {
    HELD.with_borrow(HashMap::is_empty) && GLOBALS.with_borrow(Vec::is_empty)
}

/// Takes the running request's values off the thread.
#[must_use]
pub fn take() -> Statics {
    let tables = if is_empty() { None } else { Some(Box::new((HELD.take(), GLOBALS.take()))) };

    Statics { tables, in_function: IN_FUNCTION.replace(true) }
}

/// Gives the thread the values of the request that runs again.
pub fn put(statics: Statics) {
    if statics.tables.is_some() || !is_empty() {
        let (held, globals) = statics.tables.map(|tables| *tables).unwrap_or_default();
        HELD.set(held);
        GLOBALS.set(globals);
    }
    IN_FUNCTION.set(statics.in_function);
}

/// Lets go of every value, as PHP does when a request ends.
pub fn forget() {
    // Each table is empty before its values go, whose destructors may declare one again.
    drop(HELD.take());
    drop(GLOBALS.take());
}
