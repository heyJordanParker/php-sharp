use std::io::Read;
use std::net::TcpStream;
use std::time::Duration;

use sharp_runtime::child::shell_exec;
use sharp_runtime::runs::sharp_run_answer;
use sharp_runtime::runs::sharp_run_start;
use sharp_runtime::socket;
use sharp_runtime::value::Text;

/// Leaves a program running behind the shell, which holds every descriptor the shell was started with, and writes its
/// number.
const LEFT: &str = "sleep 30 >/dev/null 2>&1 & echo $!";

fn through_shell_exec() -> Vec<u8> {
    shell_exec(LEFT.as_bytes(), &mut |why| panic!("{why}")).unwrap_or_default()
}

fn through_process_run() -> Vec<u8> {
    let request = format!("process\n\n\n7:/bin/sh2:-c{}:{LEFT}", LEFT.len());
    let answer = sharp_run_answer(sharp_run_start(Text::new(request.into_bytes()))).to_vec();
    let answer = String::from_utf8_lossy(&answer);
    let output = answer.strip_prefix("+0\n").and_then(|fields| fields.split_once(':'));

    output.and_then(|(_, rest)| rest.split_inclusive('\n').next()).unwrap_or_default().into()
}

/// A program that holds a server's port keeps a new caller waiting once the server is gone, and one that holds an
/// accepted connection keeps its caller from seeing it end.
#[test]
fn a_started_program_holds_no_listener_and_no_accepted_socket() -> Result<(), Box<dyn std::error::Error>> {
    let second = Duration::from_secs(1);
    for (how, start) in [("shell_exec", through_shell_exec as fn() -> Vec<u8>), ("Process.run", through_process_run)] {
        let listener = socket::listen(b"tcp://127.0.0.1:0").map_err(|failed| failed.message)?;
        let address = String::from_utf8(socket::name(&listener, false).ok_or("no address")?)?;
        let mut caller = TcpStream::connect(&address)?;
        caller.set_read_timeout(Some(second))?;
        let accepted = socket::accept(&listener, second, second).map_err(|failed| failed.message)?;

        let left: i32 = String::from_utf8(start())?.trim().parse()?;
        drop(accepted);
        drop(listener);
        let ended = caller.read(&mut [0]);
        let redialed = TcpStream::connect(&address);
        // SAFETY: kill only sends a signal to the program the test left running.
        if unsafe { libc::kill(left, libc::SIGKILL) } != 0 {
            return Err(format!("{how}: the program ended before it was asked about").into());
        }
        if !matches!(ended, Ok(0)) {
            return Err(format!("{how}: the program holds the accepted socket: {ended:?}").into());
        }
        if redialed.is_ok() {
            return Err(format!("{how}: the program holds the listener").into());
        }
    }

    Ok(())
}
