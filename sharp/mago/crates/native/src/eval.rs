//! PHP's `eval`: the text runs in the interpreter.

use std::io::Write;

use sharp_runtime::mixed::Mixed;

use crate::interpret;
use crate::mir::FunctionId;
use crate::mir::Program;
use crate::php;

/// Runs `text` as PHP's `eval` does, writes what it prints to `output`, and gives what it returns.
///
/// # Errors
///
/// Returns the first construct that is not interpreted yet, or what ended the text early.
pub fn run(text: &[u8], output: &mut impl Write) -> Result<Mixed, Box<dyn std::error::Error>> {
    let (classes, functions) = php::lower_script(text)?;
    let returned = interpret::evaluate(&Program { classes, functions, main: FunctionId(0) }, output)?;

    Ok(returned)
}
