//! The `process` driver: runs a program to its end on the I/O runtime's blocking pool, so a request thread never waits
//! on it. The program runs from an argument list, so no shell reads it, in a process group of its own, and its output
//! is read as it comes, so a program that writes a lot never waits on a full pipe.
//!
//! A call is the program and each argument as a `<length>:<bytes>` field, after the longest run in milliseconds, empty
//! for none, and after the file a PHP# program it starts hands its steps to, empty for none, each on a line of its own.
//! Its answer starts with `+`, the exit code, a line break, then the output and the
//! error output as fields. It is `-` for a program that ran past its timeout, which then ends with its whole process
//! group, and `!` for one that can't start.

use std::ffi::OsStr;
use std::io::Read;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::process::CommandExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use crate::driver::field;
use crate::driver::line;
use crate::reaper;

/// Runs the call `payload` holds.
pub async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let payload = payload.to_vec();

    // A stopped call drops this future and not the thread that waits for the program, which the flag tells.
    let stopped = StopsOnDrop(Arc::default());
    let flag = stopped.0.clone();

    tokio::task::spawn_blocking(move || call(&payload, &flag))
        .await
        .map_err(|error| error.to_string())?
}

struct StopsOnDrop(Arc<AtomicBool>);

impl Drop for StopsOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn call(payload: &[u8], stopped: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut rest = payload;
    let timeout: Option<u64> = String::from_utf8_lossy(line(&mut rest)?)
        .trim()
        .parse()
        .ok();
    let steps = OsStr::from_bytes(line(&mut rest)?).to_owned();
    let program = OsStr::from_bytes(field(&mut rest)?).to_owned();
    let mut arguments = Vec::new();
    while !rest.is_empty() {
        arguments.push(OsStr::from_bytes(field(&mut rest)?).to_owned());
    }
    let mut command = Command::new(&program);
    if !steps.is_empty() {
        command.env("SHARP_STEPS", steps);
    }
    reaper::bind_as_it_starts(&mut command);
    let Ok(mut child) = command
        .args(&arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
    else {
        return Ok(b"!".to_vec());
    };
    let output = reader(child.stdout.take());
    let error_output = reader(child.stderr.take());
    let waited = wait(&mut child, timeout.map(Duration::from_millis), stopped);
    reaper::release(child.id().into());
    let Some(code) = waited else {
        let _ = output.join();
        let _ = error_output.join();
        return Ok(b"-".to_vec());
    };
    let mut answer = format!("+{code}\n").into_bytes();
    for read in [output, error_output] {
        let bytes = read.join().unwrap_or_default();
        let _ = write!(answer, "{}:", bytes.len());
        answer.extend_from_slice(&bytes);
    }

    Ok(answer)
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

/// The program's exit code, -1 for a program a signal ended, as PHP reports it. Past `timeout`, or once its call is
/// stopped, it ends the program's whole process group, so no program it started is left, and gives `None`.
fn wait(child: &mut Child, timeout: Option<Duration>, stopped: &AtomicBool) -> Option<i32> {
    let deadline = timeout.map(|limit| Instant::now() + limit);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(
                status
                    .code()
                    .unwrap_or(if status.signal().is_some() { -1 } else { 0 }),
            );
        }
        if stopped.load(Ordering::Acquire) || deadline.is_some_and(|end| Instant::now() > end) {
            if let Ok(group) = i32::try_from(child.id()) {
                // SAFETY: kill only sends a signal to the process group the program leads.
                unsafe {
                    libc::kill(-group, libc::SIGTERM);
                }
            }
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_call_ends_its_program() {
        assert_eq!(
            call(b"\n\n5:sleep2:60", &AtomicBool::new(true)),
            Ok(b"-".to_vec())
        );
    }
}
