//! Ends the programs `Process.start` and `Process.run` start once the program that started them does, however that one
//! ends, whatever language they are written in.
//!
//! A program that reads no `SHARP_OWNER_FD` can't end itself, so the first one started forks one more process, which
//! reads the process groups to end from a pipe only this program writes. The kernel closes that pipe when this program
//! ends, even by `SIGKILL`, and the process then kills each group it was told of and not told to forget.

use std::io::PipeWriter;
use std::io::Write as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::process::CommandExt as _;
use std::process::Command;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// The most programs one program has running at once that end with it.
const MOST: usize = 4096;

/// The process that ends them, and the program that forked it, since a fork of that program needs its own.
struct Reaper {
    owner: u32,
    groups: PipeWriter,
}

static REAPER: Mutex<Option<Reaper>> = Mutex::new(None);

/// Ends the process group `group` leads when this program ends.
pub(crate) fn bind(group: i64) {
    if let Some(reaper) = running().as_mut() {
        // One write of 8 bytes reaches the pipe whole.
        let _ = reaper.groups.write_all(&group.to_ne_bytes());
    }
}

/// Has the program `command` starts, which must lead a process group, name that group before it runs, so it ends with
/// this program even when this one ends as it starts.
pub(crate) fn bind_as_it_starts(command: &mut Command) {
    let Some(groups) = running().as_ref().map(|reaper| reaper.groups.as_raw_fd()) else {
        return;
    };
    // SAFETY: getpid and write are safe to call between fork and exec, and the pipe stays open while this program runs.
    unsafe {
        command.pre_exec(move || {
            let group = i64::from(libc::getpid());
            libc::write(groups, (&raw const group).cast(), size_of::<i64>());
            Ok(())
        });
    }
}

/// Forgets `group`, whose leader has ended and was waited for, so the system may give its number to another program.
pub(crate) fn release(group: i64) {
    let mut reaper = REAPER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(reaper) = reaper
        .as_mut()
        .filter(|reaper| reaper.owner == std::process::id())
    {
        let _ = reaper.groups.write_all(&(-group).to_ne_bytes());
    }
}

/// This program's own reaper, forked now when it has none.
fn running() -> MutexGuard<'static, Option<Reaper>> {
    let mut reaper = REAPER.lock().unwrap_or_else(PoisonError::into_inner);
    let owner = std::process::id();
    if reaper.as_ref().is_none_or(|reaper| reaper.owner != owner) {
        *reaper = start(owner);
    }
    reaper
}

fn start(owner: u32) -> Option<Reaper> {
    let (read_end, groups) = std::io::pipe().ok()?;
    // SAFETY: the fork runs `guard` alone, which calls only what is safe between a fork and an exit.
    match unsafe { libc::fork() } {
        -1 => None,
        0 => guard(read_end.as_raw_fd()),
        _ => Some(Reaper { owner, groups }),
    }
}

/// The forked process: keeps the groups `read_end` names until it reads the end of the pipe, then kills them. It
/// allocates nothing and takes no lock, since another thread may have held one at the fork.
fn guard(read_end: libc::c_int) -> ! {
    let mut groups = [0_i64; MOST];
    // SAFETY: each call is safe between a fork and an exit, and read writes at most the 8 bytes it is given.
    unsafe {
        // A group of its own, so what ends this program's group leaves it to do its work.
        libc::setpgid(0, 0);
        for signal in 1..32 {
            libc::signal(signal, libc::SIG_DFL);
        }
        // It holds no other descriptor, so no pipe or socket of this program stays open for it.
        libc::dup2(read_end, 0);
        for descriptor in 1..libc::getdtablesize() {
            libc::close(descriptor);
        }
        loop {
            let mut told = 0_i64;
            let read = libc::read(0, (&raw mut told).cast(), size_of::<i64>());
            if read < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
            {
                continue;
            }
            if usize::try_from(read) != Ok(size_of::<i64>()) {
                break;
            }
            if told > 0 {
                // Frees the slot of each group that ended untold, as one whose program could not run.
                for slot in &mut groups {
                    if let Ok(group @ 2..) = libc::pid_t::try_from(*slot)
                        && libc::kill(-group, 0) != 0
                    {
                        *slot = 0;
                    }
                }
            }
            let (from, to) = if told > 0 { (0, told) } else { (-told, 0) };
            if let Some(slot) = groups.iter_mut().find(|slot| **slot == from) {
                *slot = to;
            }
        }
        for group in groups {
            if let Ok(group @ 2..) = libc::pid_t::try_from(group) {
                libc::kill(-group, libc::SIGKILL);
            }
        }
        libc::_exit(0)
    }
}
