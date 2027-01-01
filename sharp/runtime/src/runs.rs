//! `Process.run`: runs a program to its end on a thread of its own.
//!
//! The other tasks go on meanwhile. The program runs from an argument list, so no shell reads it, in a process group of
//! its own, and its output is read as it comes, so a program that writes a lot never waits on a full pipe.
//!
//! A request is `process`, a line, the longest run in milliseconds, empty for none, a line, the file a PHP# program it
//! starts hands its steps to, empty for none, a line, then the program and each argument as a `<length>:<bytes>` field,
//! as `ext/sharp/src/process.rs` reads it. Its answer starts with `+`, the exit code, a line break, then the output and
//! the error output as fields. It is `-` for a program that ran past its timeout, which then ends with its whole
//! process group, and `!` for one that can't start.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::io::Read;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::os::unix::process::ExitStatusExt;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use crate::value::Text;

thread_local! {
    /// The runs of this thread whose answers no one took yet.
    static RUNS: RefCell<Vec<Option<JoinHandle<Vec<u8>>>>> = const { RefCell::new(Vec::new()) };
}

/// Starts the run `request` asks for, and gives its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_run_start(request: Text) -> i64 {
    let request = ManuallyDrop::new(request).to_vec();
    let run = std::thread::spawn(move || answer(&request).unwrap_or_else(|| b"!".to_vec()));
    RUNS.with_borrow_mut(|runs| {
        let free = runs.iter().position(Option::is_none).unwrap_or_else(|| {
            runs.push(None);
            runs.len() - 1
        });
        runs[free] = Some(run);

        free as i64
    })
}

/// 1 once the run has its answer, and 0 before.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_run_over(run: i64) -> i64 {
    RUNS.with_borrow(|runs| i64::from(runs[run as usize].as_ref().is_none_or(JoinHandle::is_finished)))
}

/// The answer of a run that is over, which its number then no longer names.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_run_answer(run: i64) -> Text {
    let run = RUNS.with_borrow_mut(|runs| runs[run as usize].take());

    Text::new(run.and_then(|run| run.join().ok()).unwrap_or_else(|| b"!".to_vec()))
}

fn answer(request: &[u8]) -> Option<Vec<u8>> {
    let mut rest = request.strip_prefix(b"process\n")?;
    let end = rest.iter().position(|byte| *byte == b'\n')?;
    let timeout = String::from_utf8_lossy(&rest[..end]).parse().ok().map(Duration::from_millis);
    rest = &rest[end + 1..];
    let end = rest.iter().position(|byte| *byte == b'\n')?;
    let steps = OsStr::from_bytes(&rest[..end]);
    rest = &rest[end + 1..];
    let mut fields = Vec::new();
    while !rest.is_empty() {
        let colon = rest.iter().position(|byte| *byte == b':')?;
        let length: usize = String::from_utf8_lossy(&rest[..colon]).parse().ok()?;
        let end = colon.checked_add(1)?.checked_add(length)?;
        fields.push(OsStr::from_bytes(rest.get(colon + 1..end)?));
        rest = &rest[end..];
    }
    let (program, arguments) = fields.split_first()?;
    let mut command = Command::new(program);
    if !steps.is_empty() {
        command.env("SHARP_STEPS", steps);
    }
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn().ok()?;
    let output = reader(child.stdout.take());
    let error_output = reader(child.stderr.take());
    let Some(code) = wait(&mut child, timeout) else {
        let _ = output.join();
        let _ = error_output.join();

        return Some(b"-".to_vec());
    };
    let mut answer = format!("+{code}\n").into_bytes();
    for read in [output, error_output] {
        let bytes = read.join().unwrap_or_default();
        let _ = write!(answer, "{}:", bytes.len());
        answer.extend_from_slice(&bytes);
    }

    Some(answer)
}

/// Reads all of `pipe` on a thread of its own.
fn reader(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }

        bytes
    })
}

/// The program's exit code, -1 for a program a signal ended. Past `timeout`, it ends the program's whole process group,
/// so no program it started is left, and gives `None`.
fn wait(child: &mut Child, timeout: Option<Duration>) -> Option<i32> {
    let deadline = timeout.map(|limit| Instant::now() + limit);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status.code().unwrap_or(if status.signal().is_some() { -1 } else { 0 }));
        }
        if deadline.is_some_and(|end| Instant::now() > end) {
            if let Ok(group) = i32::try_from(child.id()) {
                // SAFETY: kill only sends a signal to the process group the program leads.
                unsafe { libc::kill(-group, libc::SIGTERM) };
            }
            let _ = child.wait();

            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
