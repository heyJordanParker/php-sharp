//! The `mail` driver: hands a message to the local mail program on the I/O runtime's blocking pool, as PHP's `mail()`
//! does, so a request thread never waits on it.
//!
//! A call is the mail program's command, as PHP's `sendmail_path` holds it, and the message, each a `<length>:<bytes>`
//! field. The shell runs the command with the message on its standard input. The answer is `+` once the program took
//! it, which it reports with exit code 0, or 75 for a message it queued to send later, and `!` otherwise.

use std::io::Write as _;
use std::process::Command;
use std::process::Stdio;

use crate::driver::field;

/// Runs the call `payload` holds.
pub async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let payload = payload.to_vec();

    tokio::task::spawn_blocking(move || {
        let mut rest = payload.as_slice();
        let command = String::from_utf8_lossy(field(&mut rest)?).into_owned();
        let message = field(&mut rest)?;

        Ok(if send(&command, message) {
            b"+".to_vec()
        } else {
            b"!".to_vec()
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

fn send(command: &str, message: &[u8]) -> bool {
    let Ok(mut program) = Command::new("/bin/sh")
        .args(["-c", command])
        .stdin(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let written = program
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(message).is_ok());

    program
        .wait()
        .is_ok_and(|status| written && matches!(status.code(), Some(0 | 75)))
}
