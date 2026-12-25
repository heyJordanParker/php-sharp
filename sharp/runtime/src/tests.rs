//! What a test program says to `sharp test`, one JSON line each.
//!
//! It names the tests of its share, then gives each one's start and what it threw. `sharp test` lists the tests in the
//! file `SHARP_TEST_LIST` names, and starts the program as `run <share> <of>`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::PoisonError;

use crate::builtin::arguments;
use crate::process;
use crate::throw::Exception;
use crate::value::Text;

struct Case {
    test: String,
    label: String,
}

static CASES: Mutex<Vec<Case>> = Mutex::new(Vec::new());

/// The file and line of the latest check.
static CHECK: Mutex<(String, i64)> = Mutex::new((String::new(), 0));

fn number(text: Option<&[u8]>) -> usize {
    text.and_then(|text| std::str::from_utf8(text).ok()).and_then(|text| text.parse().ok()).unwrap_or_default()
}

fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => quoted.extend(['\\', character]),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            '\u{0}'..='\u{1f}' => {
                let _ = write!(quoted, "\\u{:04x}", u32::from(character));
            }
            _ => quoted.push(character),
        }
    }
    quoted.push('"');

    quoted
}

fn say(line: &str) {
    let mut output = std::io::stdout().lock();
    // A `sharp test` that stopped reading has no use for the rest.
    let _ = writeln!(output, "{line}").and_then(|()| output.flush());
}

/// The test's place among the listed ones.
fn place(test: &str) -> Option<usize> {
    CASES.lock().unwrap_or_else(PoisonError::into_inner).iter().position(|case| case.test == test)
}

fn is_mine(at: usize) -> bool {
    let arguments = arguments();
    let share = number(arguments.get(2).map(Vec::as_slice));
    let of = number(arguments.get(3).map(Vec::as_slice)).max(1);
    let from = number(process::getenv(b"SHARP_TEST_FROM").as_deref());

    at % of == share && at >= from
}

/// Keeps where the check that runs next is written.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_checks(file: ManuallyDrop<Text>, line: i64) -> bool {
    *CHECK.lock().unwrap_or_else(PoisonError::into_inner) = (String::from_utf8_lossy(&file).into_owned(), line);

    true
}

/// Keeps the test when `sharp test` lists it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_add(test: ManuallyDrop<Text>, label: ManuallyDrop<Text>) -> bool {
    let test = String::from_utf8_lossy(&test).into_owned();
    let listed = process::getenv(b"SHARP_TEST_LIST")
        .and_then(|file| std::fs::read(String::from_utf8_lossy(&file).as_ref()).ok())
        .is_some_and(|list| String::from_utf8_lossy(&list).contains(&quoted(&test)));
    if listed {
        let label = String::from_utf8_lossy(&label).into_owned();
        CASES.lock().unwrap_or_else(PoisonError::into_inner).push(Case { test, label });
    }

    listed
}

/// Names the tests of this process's share before the first one runs, so each one it ends without reporting fails.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_list() -> bool {
    let cases = CASES.lock().unwrap_or_else(PoisonError::into_inner);
    let mine: Vec<String> = cases
        .iter()
        .enumerate()
        .filter(|(at, _)| is_mine(*at))
        .map(|(at, case)| {
            format!("{{\"at\":{at},\"label\":{},\"test\":{}}}", quoted(&case.label), quoted(&case.test))
        })
        .collect();
    say(&format!("\n{{\"cases\":[{}]}}", mine.join(",")));

    true
}

/// Whether this process runs the test, which it then says it starts.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_starts(test: ManuallyDrop<Text>) -> bool {
    let Some(at) = place(&String::from_utf8_lossy(&test)).filter(|&at| is_mine(at)) else {
        return false;
    };
    let label = CASES.lock().unwrap_or_else(PoisonError::into_inner)[at].label.clone();
    say(&format!("{{\"at\":{at},\"starts\":{}}}", quoted(&label)));

    true
}

/// The line break ends whatever the test printed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_passed(test: ManuallyDrop<Text>) -> bool {
    let at = place(&String::from_utf8_lossy(&test)).unwrap_or_default();
    say(&format!("\n{{\"at\":{at},\"failure\":null}}"));

    true
}

/// # Safety
///
/// `exception` points at an exception object whose name and file point at their bytes, and whose message is a `string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_test_failed(test: ManuallyDrop<Text>, exception: *const Exception) -> bool {
    let at = place(&String::from_utf8_lossy(&test)).unwrap_or_default();
    // SAFETY: the caller's contract above.
    let exception = unsafe { exception.as_ref() };
    let (file, line) = CHECK.lock().unwrap_or_else(PoisonError::into_inner).clone();
    // SAFETY: the caller's contract above.
    let failure = exception.map(|exception| unsafe { exception.failure(&file, line) }).unwrap_or_default();
    say(&format!("\n{{\"at\":{at},\"failure\":{}}}", quoted(&failure)));

    true
}
