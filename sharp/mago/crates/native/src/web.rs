//! A web program: a project with `app/Web.sharp`.
//!
//! Each request makes the class there and runs its `main(HttpContext)`, and what that writes to `context.response` is
//! the response. sharp/runtime/web serves it.

use crate::mir;

/// The file whose class's `main` method answers each request.
pub const ENTRY: &str = "app/Web.sharp";

/// The class whose `context` method makes the `HttpContext` that `main` takes, by its key.
pub const FEATURE: &str = "sharp\\net\\systemhttpresponsefeature";

/// The class of the request, by its key.
pub(crate) const CONTEXT: &str = "sharp\\net\\httpcontext";

/// The class of `context.response`.
pub(crate) const RESPONSE: &str = "Sharp\\Net\\HttpResponseWriter";

/// The name of the start of a web program, which the server runs for each request.
pub(crate) const START: &[u8] = b"serve";

/// The file whose `main` the program starts from, where `files` are the files of its classes.
pub(crate) fn entry<'file>(mut files: impl Iterator<Item = &'file [u8]>) -> &'static str {
    if files.any(|file| file == ENTRY.as_bytes()) { ENTRY } else { crate::front::PROGRAM }
}

/// Whether `program` answers requests.
#[must_use]
pub fn serves(program: &mir::Program) -> bool {
    program.functions.get(program.main.0).is_some_and(|start| start.name == START)
}
