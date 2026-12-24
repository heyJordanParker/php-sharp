//! The library a native PHP# web program links: sharp/runtime and its HTTP server. The program's `main` calls
//! [`sharp_serve`] with the function that answers each request.

use std::ffi::{CStr, c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;

use sharp_runtime::throw;
use sharp_runtime::value::{Reference, Text};
use sharp_server::{Request, Response, Serving, Settings};

/// Gives the text that answers a request, or none and the exception that left it.
type Handle = unsafe extern "C" fn(thrown: *mut Option<Reference>) -> Option<Text>;

/// Serves the program's `handle` until a stop signal, and gives the exit code `main` returns. `--listen <address>`
/// takes the place of the settings' address.
///
/// # Safety
///
/// `arguments` points at `count` strings that end in zero, `settings` at the `length` bytes of the program's
/// `server.json`, and `handle` gives a `string` or an exception.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_serve(
    count: c_int,
    arguments: *const *const c_char,
    settings: *const u8,
    length: usize,
    handle: Handle,
) -> c_int {
    // SAFETY: the caller's contract above.
    let arguments: Vec<&CStr> = (0..usize::try_from(count).unwrap_or(0))
        .map(|index| unsafe { CStr::from_ptr(*arguments.add(index)) })
        .collect();
    let listen = match arguments.get(1..).unwrap_or_default() {
        [] => None,
        [flag, address] if flag.to_bytes() == b"--listen" => {
            Some(std::ffi::OsStr::from_bytes(address.to_bytes()).to_string_lossy().into_owned())
        }
        _ => {
            eprintln!("error: this program takes --listen <address> and nothing else.");
            return 2;
        }
    };
    // SAFETY: the caller's contract above.
    let settings = unsafe { std::slice::from_raw_parts(settings, length) };
    let settings: Settings = match serde_json::from_slice(settings) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("error: the program's server settings: {error}");
            return 1;
        }
    };
    let app = move |_: &Request<'_>| answer(handle);
    let serving = Serving { listen, public: None, builds: None };
    c_int::from(sharp_server::run_replaceable(Box::leak(Box::new(app)), settings, serving) != ExitCode::SUCCESS)
}

fn answer(handle: Handle) -> Response {
    let mut thrown = None;
    // SAFETY: `sharp_serve`'s caller gives a `handle` that writes its exception to `thrown`.
    let text = unsafe { handle(&raw mut thrown) };
    let headers = b"content-type: text/plain; charset=utf-8\r\n".to_vec();
    match (text, thrown) {
        (Some(text), None) => Response { status: 200, headers, body: text.to_vec() },
        (_, thrown) => {
            if let Some(exception) = thrown {
                // SAFETY: `handle` writes an exception and nothing else there.
                eprintln!("error: {}", unsafe { throw::describe(&exception) });
            }
            Response { status: 500, headers, body: Vec::new() }
        }
    }
}
