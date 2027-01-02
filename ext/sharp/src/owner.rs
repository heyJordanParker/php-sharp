//! Binds each PHP# program to the process that started it, so none outlives it, not even one ended by `SIGKILL`.
//!
//! Each engine holds the write end of a pipe of its own until it ends, which the kernel closes for it however it ends,
//! and hands the programs it starts the read end, named by `SHARP_OWNER_FD`. Each of them reads it, and ends once the
//! read does, with its process group when it leads one. A program started detached is handed no name to read.

const OWNER: &str = "SHARP_OWNER_FD";

/// The lowest descriptor the read end takes, above those a program opens for itself, so a program that closes it and
/// opens another of its own is not mistaken for one whose owner ended.
const LOWEST: libc::c_int = 200;

/// Watches the owner the environment names, and becomes the owner of the programs started from here on. The engine
/// calls it once, as it starts, before it starts a thread.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_owner_watch() {
    if let Some(owner) = std::env::var(OWNER)
        .ok()
        .and_then(|value| value.parse().ok())
    {
        watch(owner);
    }

    let mut pipe = [0 as libc::c_int; 2];
    // SAFETY: pipe writes the two descriptors it makes into the array.
    if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
        return;
    }
    // SAFETY: fcntl and close are given the descriptors just made, whose read end is moved and write end stays.
    let read_end = unsafe {
        libc::fcntl(pipe[1], libc::F_SETFD, libc::FD_CLOEXEC);
        let read_end = libc::fcntl(pipe[0], libc::F_DUPFD, LOWEST);
        libc::close(pipe[0]);
        read_end
    };
    if read_end >= 0 {
        // SAFETY: no other thread runs yet, as the engine's start calls this.
        unsafe { std::env::set_var(OWNER, read_end.to_string()) };
    }
}

/// Ends this program once the read of `owner` does, on a thread that takes no signal.
fn watch(owner: libc::c_int) {
    // SAFETY: fcntl only marks the descriptor, so a program started from here reads its own owner's alone.
    if unsafe { libc::fcntl(owner, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return;
    }
    // SAFETY: the sets are written by sigfillset and pthread_sigmask before they are read.
    let previous = unsafe {
        let mut every = std::mem::zeroed();
        let mut previous = std::mem::zeroed();
        libc::sigfillset(&mut every);
        libc::pthread_sigmask(libc::SIG_SETMASK, &every, &mut previous);
        previous
    };
    // A thread inherits the mask of the one that starts it.
    let _ = std::thread::Builder::new()
        .name("sharp-owner".to_owned())
        .spawn(move || {
            let mut byte = 0_u8;
            loop {
                // SAFETY: read writes at most the one byte it is given.
                match unsafe { libc::read(owner, (&raw mut byte).cast(), 1) } {
                    0 => break,
                    count if count > 0 => {}
                    _ if std::io::Error::last_os_error().kind()
                        == std::io::ErrorKind::Interrupted => {}
                    _ => return,
                }
            }
            // SAFETY: getpid, getpgrp and kill only name and signal this program and the group it leads.
            unsafe {
                let own = libc::getpid();
                libc::kill(
                    if libc::getpgrp() == own { -own } else { own },
                    libc::SIGKILL,
                );
            }
        });
    // SAFETY: restores the mask the engine's start had.
    unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &previous, std::ptr::null_mut()) };
}
