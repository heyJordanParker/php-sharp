//! What a test program says to `sharp test`, one report each: a record separator, a line of JSON and a line break. The
//! separator ends whatever a test printed before it.
//!
//! It names the tests of its share, then what each one threw, in that order. `sharp test` lists the tests in the file
//! `SHARP_TEST_LIST` names, and starts the program as `run <share> <of>`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::PoisonError;

use crate::builtin::arguments;
use crate::process;
use crate::throw::Exception;
use crate::value::Reference;
use crate::value::Text;

struct Case {
    /// Which of the program's runs it is, since one test has a run for each of its arguments.
    run: i64,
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

fn say(report: &str) {
    let mut output = std::io::stdout().lock();
    // A `sharp test` that stopped reading has no use for the rest.
    let _ = writeln!(output, "\u{1e}{report}").and_then(|()| output.flush());
}

/// The run's place among the listed ones.
fn place(run: i64) -> Option<usize> {
    CASES.lock().unwrap_or_else(PoisonError::into_inner).iter().position(|case| case.run == run)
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
pub extern "C" fn sharp_test_add(run: i64, test: ManuallyDrop<Text>, label: ManuallyDrop<Text>) -> bool {
    let test = String::from_utf8_lossy(&test).into_owned();
    let listed = process::getenv(b"SHARP_TEST_LIST")
        .and_then(|file| std::fs::read(String::from_utf8_lossy(&file).as_ref()).ok())
        .is_some_and(|list| String::from_utf8_lossy(&list).contains(&quoted(&test)));
    if listed {
        let label = String::from_utf8_lossy(&label).into_owned();
        CASES.lock().unwrap_or_else(PoisonError::into_inner).push(Case { run, test, label });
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
        .map(|(at, case)| format!("{{\"at\":{at},\"label\":{},\"test\":{}}}", quoted(&case.label), quoted(&case.test)))
        .collect();
    say(&format!("{{\"cases\":[{}]}}", mine.join(",")));

    true
}

thread_local! {
    /// The test that runs now, and each singleton it or the app it sends requests to has built.
    static RUNNING: RefCell<(i64, HashMap<i64, Reference>)> = RefCell::default();
}

/// Whether this process runs the test, which then starts with no singleton built.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_runs(run: i64) -> bool {
    let runs = place(run).is_some_and(is_mine);
    if runs {
        // What the test before built goes once nothing is borrowed, since its end may run code.
        drop(RUNNING.replace((run, HashMap::new())));
    }

    runs
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_current() -> i64 {
    RUNNING.with_borrow(|(run, _)| *run)
}

/// The singleton of the binding, or null before the running test built it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_kept(binding: i64) -> Option<Reference> {
    RUNNING.with_borrow(|(_, kept)| kept.get(&binding).cloned())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_keep(binding: i64, built: ManuallyDrop<Reference>) -> bool {
    RUNNING.with_borrow_mut(|(_, kept)| kept.insert(binding, Reference::clone(&built)));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_test_passed(run: i64) -> bool {
    let at = place(run).unwrap_or_default();
    say(&format!("{{\"at\":{at},\"failure\":null}}"));

    true
}

/// # Safety
///
/// `exception` points at an exception object whose name and file point at their bytes, and whose message is a `string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_test_failed(run: i64, exception: *const Exception) -> bool {
    let at = place(run).unwrap_or_default();
    // SAFETY: the caller's contract above.
    let exception = unsafe { exception.as_ref() };
    let (file, line) = CHECK.lock().unwrap_or_else(PoisonError::into_inner).clone();
    // SAFETY: the caller's contract above.
    let failure = exception.map(|exception| unsafe { exception.failure(&file, line) }).unwrap_or_default();
    say(&format!("{{\"at\":{at},\"failure\":{}}}", quoted(&failure)));

    true
}
