//! PHP's `eval`: the text runs in the interpreter.

use std::io::Write;

use crate::interpret;
use crate::mir::FunctionId;
use crate::mir::Program;
use crate::php;

/// Runs `text` as PHP's `eval` does, and writes what it prints to `output`.
///
/// # Errors
///
/// Returns the first construct that is not interpreted yet, or what ended the text early.
pub fn run(text: &[u8], output: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let (classes, functions) = php::lower_script(text)?;
    interpret::run(&Program { classes, functions, main: FunctionId(0) }, output)?;

    Ok(())
}
