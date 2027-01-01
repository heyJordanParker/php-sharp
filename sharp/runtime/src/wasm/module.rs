//! What the host of a module calls of a program once its `main` ran: the methods it exports, whose functions the
//! compiler writes, and the texts they take and give.

use std::cell::RefCell;
use std::ffi::c_void;

use super::host;
use crate::names::Words;
use crate::throw::Exception;
use crate::value::Text;

/// What one module has one of, as it runs one thread.
struct Here<T>(T);

// SAFETY: a module runs one thread.
unsafe impl<T> Sync for Here<T> {}

/// The text the last call gave, which the host reads before its next one. So a call that gives a text is one call, and
/// none lets go of it.
static GIVEN: Here<RefCell<Option<Text>>> = Here(RefCell::new(None));

/// Sends on what `main` wrote, as the program goes on once it returns.
#[unsafe(no_mangle)]
extern "C" fn sharp_module_started() {
    crate::console::flush();
}

/// A text of `length` bytes for the host to fill before it passes it.
#[unsafe(no_mangle)]
extern "C" fn sharp_module_room(length: usize) -> Text {
    // SAFETY: the host writes each byte before the program reads one.
    unsafe { Text::written(length, |_| ()) }
}

/// The text at the address the host passed, whose holder comes with it, or null at 0.
///
/// # Safety
///
/// `address` is 0 or one that [`sharp_module_room`] gave, whose holder nothing took.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_module_text(address: usize) -> Option<Text> {
    // SAFETY: the caller's contract above, and a text is the address of its object.
    unsafe { std::mem::transmute(address) }
}

/// Lets go of a text the host passed to a call that did not run.
#[unsafe(no_mangle)]
extern "C" fn sharp_module_drop(text: Option<Text>) {
    drop(text);
}

/// The address of a text a method gave, for the host to read.
#[unsafe(no_mangle)]
extern "C" fn sharp_module_give(text: Option<Text>) -> *const c_void {
    let at = text.as_ref().map_or(std::ptr::null(), |text| text.address());
    // What a text holds runs no code of the program, so nothing borrows this again.
    *GIVEN.0.borrow_mut() = text;

    at
}

/// Gives the host the exception a method threw, which it throws once the call returns.
///
/// # Safety
///
/// `exception` is an exception object, whose holder comes with it.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_module_raise(exception: *const Exception) {
    // SAFETY: the caller's contract above.
    let held = unsafe { Words::object(exception.cast()).take() };
    // SAFETY: the object is an exception, and `held` holds it to the end of the call.
    let exception = unsafe { &*exception };
    // SAFETY: as above.
    let [name, message, file] = unsafe { exception.parts() };
    // SAFETY: as above, and the host reads the bytes before the call returns.
    unsafe {
        host::raise(
            name.as_ptr(),
            name.len(),
            message.as_ptr(),
            message.len(),
            file.as_ptr(),
            file.len(),
            exception.line() as f64,
        );
    }
    drop(held);
}
