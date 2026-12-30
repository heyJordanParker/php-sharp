//! What a request's PHP texts keep between calls.
//!
//! Each `static` declaration has one shared value. Each global has one value, which the frame that runs borrows from
//! the table and gives back before any other code runs.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStringExt;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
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
    static COPIED: RefCell<Vec<Copied>> = const { RefCell::new(Vec::new()) };
    /// Each lasting statics object that has no first values yet, and what leads to it.
    static STARTING: RefCell<Vec<(*mut *mut u8, *mut u8)>> = const { RefCell::new(Vec::new()) };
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

/// What a superglobal of the name holds for the request, made by the first code that names it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_superglobal(name: ManuallyDrop<Text>) -> Shared {
    found(&name).unwrap_or_else(|| {
        let shared = Shared::new(first_of(&name));
        keep(name.to_vec(), shared.clone());

        shared
    })
}

/// What a superglobal starts as in a program no web request runs.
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
            held.insert(Key::Text(Text::new(key.to_vec())), text(program.clone()));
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

/// A compiled object's header, whose table starts with what frees the object and what it holds. A statics object's
/// count starts where no release can end it, since the code that reads it counts no holder.
#[repr(C)]
struct Header {
    count: i64,
    table: *const unsafe extern "C" fn(*mut Header),
}

/// A compiled class's statics as one request has them: the object the program holds them in, and the request's copy.
struct Copied(*const u8, *mut Header);

impl Drop for Copied {
    fn drop(&mut self) {
        // SAFETY: the copy is a compiled object, which only this holds.
        let header = unsafe { &*self.1 };
        // SAFETY: an object's table is there as long as the program.
        let free = unsafe { header.table.read() };
        // SAFETY: the first entry of an object's table frees it and releases what it holds.
        unsafe { free(self.1) };
    }
}

/// The running request's copy of the statics the program holds at `held`, which starts as that object does.
///
/// # Safety
///
/// `held` is an object of `size` bytes that no code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics(held: *const u8, size: usize) -> *mut u8 {
    if let Some(copy) = COPIED.with_borrow(|copied| copied.iter().find(|one| one.0 == held).map(|one| one.1)) {
        return copy.cast();
    }
    let copy = crate::heap::sharp_allocate(size);
    // SAFETY: the caller's contract above, and `copy` has room for `size` bytes.
    unsafe { copy.copy_from_nonoverlapping(held, size) };
    #[expect(clippy::cast_ptr_alignment, reason = "an object starts at a multiple of 8")]
    let header = copy.cast::<Header>();
    COPIED.with_borrow_mut(|copied| copied.push(Copied(held, header)));

    copy
}

/// The thread's own copy of the statics the program holds at `held`, which nothing changes once they have their first
/// values. `slot` leads to it from then on.
///
/// # Safety
///
/// `held` is an object of `size` bytes that no code writes, and `slot` is there as long as the thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_lasting(held: *const u8, size: usize, slot: *mut *mut u8) -> *mut u8 {
    let copy = crate::heap::sharp_allocate(size);
    // SAFETY: the caller's contract above, and `copy` has room for `size` bytes.
    unsafe { copy.copy_from_nonoverlapping(held, size) };
    // SAFETY: the caller's contract above.
    unsafe { slot.write(copy) };
    STARTING.with_borrow_mut(|starting| starting.push((slot, copy)));

    copy
}

/// Says that the lasting statics at `object` have all their first values.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_ready(object: *const u8) -> bool {
    STARTING.with_borrow_mut(|starting| starting.retain(|(_, copy)| copy.cast_const() != object));

    true
}

/// The values the statics and globals of one request hold. The places of the globals' names are the code's.
pub struct Statics {
    held: HashMap<Vec<u8>, Shared>,
    globals: Vec<Global>,
    in_function: bool,
    copied: Vec<Copied>,
}

/// Takes the running request's values off the thread.
#[must_use]
pub fn take() -> Statics {
    Statics {
        held: HELD.take(),
        globals: GLOBALS.take(),
        in_function: IN_FUNCTION.replace(true),
        copied: COPIED.take(),
    }
}

/// Gives the thread the values of the request that runs again.
pub fn put(statics: Statics) {
    HELD.set(statics.held);
    GLOBALS.set(statics.globals);
    IN_FUNCTION.set(statics.in_function);
    COPIED.set(statics.copied);
}

/// Lets go of every value, as PHP does when a request ends.
pub fn forget() {
    // Each table is empty before its values go, whose destructors may declare one again.
    drop(HELD.take());
    drop(GLOBALS.take());
    drop(COPIED.take());
    // The request ended while they got their first values, so the next one starts them again.
    for (slot, _) in STARTING.take() {
        // SAFETY: `sharp_statics_lasting`'s caller gives a slot that is there as long as the thread.
        unsafe { slot.write(std::ptr::null_mut()) };
    }
}
