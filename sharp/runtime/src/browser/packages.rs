//! The calls between a page's program and its packages from npm, which `bridge.js` makes.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use super::tasks;
use crate::json::JAVASCRIPT;
use crate::json::json_written;
use crate::mixed::Mixed;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Calls what the text names with what it gives, and writes the answer before it gives its length.
    safe fn ask(text: *const u8, length: usize) -> usize;
    /// As `ask`, for an answer that comes later, to the request of the number.
    safe fn wait_for(number: u32, text: *const u8, length: usize);
    /// The first code point of the entity of the name, with the second of the few that have two above it, or 0.
    safe fn entity(name: *const u8, length: usize) -> u64;
    /// What the callback that runs gives.
    safe fn gives(text: *const u8, length: usize);
}

thread_local! {
    /// The functions a package was given, by number.
    static CALLBACKS: RefCell<Vec<Reference>> = const { RefCell::new(Vec::new()) };
    /// What the package gives the callback that runs.
    static GIVEN: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// The code points of the named entity of HTML, the second 0 for most.
pub(crate) fn named_entity(name: &[u8]) -> Option<(u32, u32)> {
    let code = entity(name.as_ptr(), name.len());

    (code != 0).then_some((code as u32, (code >> 32) as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_ask(text: ManuallyDrop<Text>) -> Text {
    ask(text.as_ptr(), text.len());

    tasks::reserved()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_wait(text: ManuallyDrop<Text>) -> i64 {
    let number = tasks::requested();
    wait_for(number as u32, text.as_ptr(), text.len());

    number as i64
}

/// Keeps the closure as the callback of the number, or as a new one below 0, and gives its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_callback(number: i64, closure: ManuallyDrop<Reference>) -> i64 {
    let closure = Reference::clone(&closure);
    CALLBACKS.with_borrow_mut(|callbacks| {
        if let Some(held) = usize::try_from(number).ok().and_then(|number| callbacks.get_mut(number)) {
            *held = closure;

            return number;
        }
        callbacks.push(closure);

        callbacks.len() as i64 - 1
    })
}

/// What `bridge.js` reads the value from, or nothing for one that JavaScript has nothing for.
///
/// # Safety
///
/// `value` points at a value of any type as compiled code holds it, which keeps its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_js_json(value: *const Slot) -> Text {
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });

    Text::new(json_written(&value, JAVASCRIPT, 0).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_given() -> Text {
    Text::new(GIVEN.with_borrow(Clone::clone))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_give(text: ManuallyDrop<Text>) {
    gives(text.as_ptr(), text.len());
}

/// Runs the callback with what the browser wrote. `turns` says it gives nothing, so it may have changed the page.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_call(number: u32, turns: bool) {
    GIVEN.set(tasks::reserved().to_vec());
    if let Some(closure) = CALLBACKS.with_borrow(|callbacks| callbacks.get(number as usize).cloned()) {
        tasks::called_back(&closure, turns);
    }
}
