//! What a program asks of its process, which a module has none of. Its environment is what the host started it with, and
//! then its own.

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::ValueError;
use crate::value::Text;
use crate::wasm::host;

thread_local! {
    static VARIABLES: RefCell<BTreeMap<Vec<u8>, Vec<u8>>> = RefCell::new(variables());
}

fn variables() -> BTreeMap<Vec<u8>, Vec<u8>> {
    let parts = host::given_texts(true).into_iter().filter_map(|variable| {
        let at = variable.iter().position(|&byte| byte == b'=')?;

        Some((variable[..at].to_vec(), variable[at + 1..].to_vec()))
    });

    parts.collect()
}

/// Ends the program with the exit code: the call of the module that runs it throws.
pub fn exit(code: i32) -> ! {
    host::exit(code)
}

/// PHP's `getenv` of one name.
#[must_use]
pub fn getenv(name: &[u8]) -> Option<Vec<u8>> {
    VARIABLES.with_borrow(|variables| variables.get(name).cloned())
}

/// Each variable of the environment.
pub fn environment() -> impl Iterator<Item = (Vec<u8>, Vec<u8>)> {
    VARIABLES.with_borrow(BTreeMap::clone).into_iter()
}

/// PHP's `putenv`: sets what `NAME=value` says, and unsets a `NAME` alone.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an assignment with no name.
pub fn putenv(assignment: &[u8]) -> Result<bool, ValueError> {
    let end = assignment.iter().position(|&byte| byte == b'=');
    let name = &assignment[..end.unwrap_or(assignment.len())];
    if name.is_empty() {
        return Err(ValueError("putenv(): Argument #1 ($assignment) must have a valid syntax"));
    }
    VARIABLES.with_borrow_mut(|variables| match end {
        Some(end) => variables.insert(name.to_vec(), assignment[end + 1..].to_vec()),
        None => variables.remove(name),
    });

    Ok(true)
}

/// As `Environment.set` calls it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_putenv(assignment: std::mem::ManuallyDrop<Text>) -> bool {
    putenv(&assignment).unwrap_or(false)
}

/// PHP's `usleep`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a time below 0.
pub fn usleep(microseconds: i64) -> Result<(), ValueError> {
    if microseconds < 0 {
        return Err(ValueError("usleep(): Argument #1 ($microseconds) must be between 0 and 4294967295"));
    }
    crate::clock::sleep(std::time::Duration::from_micros(microseconds.unsigned_abs()));

    Ok(())
}

/// PHP's `gethostname`, which the environment says, as a shell's does.
#[must_use]
pub fn gethostname() -> Option<Vec<u8>> {
    Some(getenv(b"HOSTNAME").unwrap_or_else(|| b"localhost".to_vec()))
}

/// `Internal.processorCount`: a module runs on one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_processor_count() -> i64 {
    1
}
