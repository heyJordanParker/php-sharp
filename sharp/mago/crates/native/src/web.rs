//! A web program, a project with `app/Web.sharp`: each request makes the class there and runs its `main`, whose `string`
//! is the response. sharp/runtime/web serves it.

use crate::mir;
use crate::mir::Type;

/// The file whose class's `main` method answers each request.
const ENTRY: &str = "app/Web.sharp";

/// The file whose `main` the program starts from, and what it may give, where `files` are the files of its classes.
pub(crate) fn entry<'file>(mut files: impl Iterator<Item = &'file [u8]>) -> (&'static str, &'static [Option<Type>]) {
    if files.any(|file| file == ENTRY.as_bytes()) {
        (ENTRY, &[Some(Type::Text)])
    } else {
        (crate::front::PROGRAM, &[None, Some(Type::Int)])
    }
}

/// Whether `program` serves requests, as its start gives a response.
#[must_use]
pub fn serves(program: &mir::Program) -> bool {
    program.functions.get(program.main.0).is_some_and(|start| start.returns == Some(Type::Text))
}
