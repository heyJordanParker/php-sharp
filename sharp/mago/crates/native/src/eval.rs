//! PHP's `eval`, and the `include` of a file while the program runs: the text runs in the interpreter.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use mago_hash::HashMap;
use mago_hash::HashSet;

use sharp_runtime::console;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Text;

use crate::interpret;
use crate::interpret::Prepared;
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

thread_local! {
    /// Each included file's instructions, kept until the file changes.
    static FILES: RefCell<HashMap<PathBuf, (SystemTime, Rc<Prepared>)>> = RefCell::default();
    /// The files included so far, which an `include_once` passes over.
    static INCLUDED: RefCell<HashSet<PathBuf>> = RefCell::default();
}

/// Runs the PHP file as `include` does, and gives what it returns, or none when no file is there. With `once`, a file
/// included before gives `true` and does not run again.
///
/// # Errors
///
/// Returns the first construct that is not interpreted yet, or what ended the file early.
pub fn include(path: &Path, once: bool, output: &mut impl Write) -> Result<Option<Mixed>, Box<dyn std::error::Error>> {
    let (Ok(full), Ok(changed)) = (path.canonicalize(), path.metadata().and_then(|file| file.modified())) else {
        return Ok(None);
    };
    if !INCLUDED.with_borrow_mut(|included| included.insert(full.clone())) && once {
        return Ok(Some(Mixed::Bool(true)));
    }
    let kept =
        FILES.with_borrow(|files| files.get(&full).filter(|kept| kept.0 == changed).map(|kept| Rc::clone(&kept.1)));
    let prepared = match kept {
        Some(prepared) => prepared,
        None => {
            let (classes, functions) = php::lower_file(&full.to_string_lossy(), &std::fs::read(&full)?)?;
            let prepared = Rc::new(Prepared::new(&Program { classes, functions, main: FunctionId(0) })?);
            FILES.with_borrow_mut(|files| files.insert(full, (changed, Rc::clone(&prepared))));

            prepared
        }
    };

    Ok(Some(prepared.evaluate(output)?))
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
    words(run(&text, &mut Console).unwrap_or_else(|error| panic!("{error}")))
}

/// What an `include` in compiled PHP calls, which gives `false` for a file that is not there.
///
/// # Panics
///
/// Panics where the file is not interpreted yet, or ends early.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_include(path: Text, once: bool) -> Words {
    words(included(&path, once).unwrap_or(Mixed::Bool(false)))
}

/// What a `require` in compiled PHP calls.
///
/// # Panics
///
/// Panics for a file that is not there, and where `sharp_include` does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_require(path: Text, once: bool) -> Words {
    words(included(&path, once).unwrap_or_else(|| panic!("require: no file at {}", String::from_utf8_lossy(&path))))
}

fn included(path: &[u8], once: bool) -> Option<Mixed> {
    let path = Path::new(OsStr::from_bytes(path));

    include(path, once, &mut Console).unwrap_or_else(|error| panic!("{error}"))
}

fn words(value: Mixed) -> Words {
    let [word, tag] = value.into_slot();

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
