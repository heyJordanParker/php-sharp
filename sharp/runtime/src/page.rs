//! What the program of a page asks the browser while it runs.

use std::mem::ManuallyDrop;

use crate::value::Text;

/// `Internal.askPage`: what the browser answers the request, as the page's script gives it. A program outside a browser
/// gets no answer.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_ask(request: ManuallyDrop<Text>) -> Text {
    Text::new(answer(&request))
}

#[cfg(not(target_arch = "wasm32"))]
const fn answer(_request: &[u8]) -> Vec<u8> {
    Vec::new()
}

#[cfg(target_arch = "wasm32")]
fn answer(request: &[u8]) -> Vec<u8> {
    #[link(wasm_import_module = "sharp")]
    unsafe extern "C" {
        /// Asks the page's script, which keeps its answer and gives the length of it.
        fn ask(request: *const u8, length: usize) -> usize;
        /// Writes the answer the script kept to the bytes.
        fn answer(bytes: *mut u8);
    }

    // SAFETY: the host reads the request before the call returns.
    let length = unsafe { ask(request.as_ptr(), request.len()) };
    let mut bytes = vec![0; length];
    // SAFETY: the host writes the answer, whose length it gave, before the call returns.
    unsafe { answer(bytes.as_mut_ptr()) };

    bytes
}
