//! PHP's `eval`: the text runs in the interpreter.

use std::io::Write;

use sharp_runtime::console;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Text;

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

/// A value of any type as compiled code takes it.
#[repr(C)]
pub struct Words {
    word: u64,
    tag: u64,
}

/// What an `eval` in compiled PHP calls. What the text prints goes where the program's own output goes.
///
/// # Panics
///
/// Panics where the text is not interpreted yet, or ends early.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_eval(text: Text) -> Words {
    let returned = run(&text, &mut Console).unwrap_or_else(|error| panic!("{error}"));
    let [word, tag] = returned.into_slot();

    Words { word, tag }
}

/// Standard output, or the innermost output buffer the program has started.
struct Console;

impl Write for Console {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        console::write(|output| output.write_all(bytes));

        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        console::write(|output| output.flush());

        Ok(())
    }
}
