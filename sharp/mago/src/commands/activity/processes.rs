//! The processes a step started, by the system's own numbers: what they worked, how many of their threads can run,
//! and how to end them.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::commands::activity::Look;

/// What one process has used: its work, with that of the programs it reaped, and the time its first thread has stood
/// in line for a processor.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Used {
    pub work: Duration,
    pub in_line: Duration,
}

pub(crate) fn used(pid: u32) -> Used {
    let Ok(pid) = i32::try_from(pid) else {
        return Used::default();
    };
    let work = system::process(pid).map_or(Duration::ZERO, |process| process.worked);

    Used { work, in_line: system::in_line(pid) }
}

/// The processor time the calling thread has used.
pub(crate) fn thread_work() -> Duration {
    system::thread_work()
}

/// The processes a step started, under this one.
#[derive(Debug)]
pub(crate) struct Started {
    /// The work of this process and of the ones it had reaped when the step started.
    before: Duration,
    /// The work of this process that only the looks did.
    looking: Duration,
    /// The part of it the last look added.
    last_look: Duration,
    /// Each process a look saw, with when it started, so one whose parent ended is still ended.
    seen: BTreeMap<i32, u64>,
}

/// One process, as the system tells it.
struct Process {
    started: u64,
    /// Its work, and that of the processes it reaped.
    worked: Duration,
    running: usize,
}

impl Started {
    pub(crate) fn new() -> Self {
        Self {
            before: system::own_work() + system::reaped_work(),
            looking: Duration::ZERO,
            last_look: Duration::ZERO,
            seen: BTreeMap::new(),
        }
    }

    pub(crate) fn look(&mut self) -> Look {
        let thread = system::thread_work();
        // Reaped first, so a process reaped between the two reads is counted by neither, never by both.
        let mut worked = self.worked();
        let mut running = 0;
        for pid in system::descendants() {
            if let Some(process) = system::process(pid) {
                self.seen.insert(pid, process.started);
                worked += process.worked;
                running += process.running;
            }
        }
        self.last_look = system::thread_work().saturating_sub(thread);
        self.looking += self.last_look;

        Look { running, worked }
    }

    /// As [`Self::look`], for a step this process's own threads run too, the one that looks left out.
    pub(crate) fn look_with_itself(&mut self) -> Look {
        let thread = system::thread_work();
        let mut look = self.look();
        let itself = i32::try_from(std::process::id()).ok().and_then(system::process);
        look.running += itself.map_or(0, |process| process.running.saturating_sub(1));
        self.looking += system::thread_work().saturating_sub(thread).saturating_sub(self.last_look);

        look
    }

    /// The work of the step once every process it started has ended and been reaped.
    pub(crate) fn worked(&self) -> Duration {
        (system::own_work() + system::reaped_work()).saturating_sub(self.before + self.looking)
    }

    /// Ends each process the step started. Each is stopped before any is ended, so none starts another meanwhile.
    pub(crate) fn end(&mut self) {
        let mut stopped = BTreeMap::new();
        loop {
            let found: Vec<(i32, u64)> = system::descendants()
                .into_iter()
                .chain(self.seen.keys().copied())
                .filter(|pid| !stopped.contains_key(pid))
                .filter_map(|pid| system::process(pid).map(|process| (pid, process.started)))
                .filter(|(pid, started)| self.seen.get(pid).is_none_or(|seen| seen == started))
                .collect();
            if found.is_empty() {
                break;
            }
            for (pid, started) in found {
                system::stop(pid);
                stopped.insert(pid, started);
            }
        }
        for pid in stopped.keys() {
            system::kill(*pid);
        }
    }
}

#[cfg(unix)]
mod unix {
    use std::time::Duration;

    fn used(who: libc::c_int) -> Duration {
        // SAFETY: getrusage writes only the structure it is given, and zeroes are a value of it.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            libc::getrusage(who, &raw mut usage);
            usage
        };
        let time = |time: libc::timeval| {
            Duration::from_secs(u64::try_from(time.tv_sec).unwrap_or_default())
                + Duration::from_micros(u64::try_from(time.tv_usec).unwrap_or_default())
        };

        time(usage.ru_utime) + time(usage.ru_stime)
    }

    pub(super) fn own_work() -> Duration {
        used(libc::RUSAGE_SELF)
    }

    pub(super) fn reaped_work() -> Duration {
        used(libc::RUSAGE_CHILDREN)
    }

    pub(super) fn thread_work() -> Duration {
        // SAFETY: clock_gettime writes only the structure it is given, and zeroes are a value of it.
        let time = unsafe {
            let mut time: libc::timespec = std::mem::zeroed();
            libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time);
            time
        };

        Duration::new(u64::try_from(time.tv_sec).unwrap_or_default(), u32::try_from(time.tv_nsec).unwrap_or_default())
    }

    pub(super) fn stop(pid: i32) {
        // SAFETY: kill takes no memory of ours.
        unsafe {
            libc::kill(pid, libc::SIGSTOP);
        }
    }

    pub(super) fn kill(pid: i32) {
        // SAFETY: kill takes no memory of ours.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::time::Duration;

    use super::Process;
    pub(super) use super::unix::*;

    pub(super) fn descendants() -> Vec<i32> {
        let mut found = Vec::new();
        let mut parents = vec![i32::try_from(std::process::id()).unwrap_or_default()];
        while let Some(parent) = parents.pop() {
            for task in tasks(parent) {
                let children = std::fs::read_to_string(format!("/proc/{parent}/task/{task}/children"));
                for child in children.unwrap_or_default().split_ascii_whitespace().filter_map(|pid| pid.parse().ok()) {
                    found.push(child);
                    parents.push(child);
                }
            }
        }

        found
    }

    pub(super) fn process(pid: i32) -> Option<Process> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields = fields(&stat)?;
        let number = |index: usize| fields.get(index).and_then(|field| field.parse::<u64>().ok());
        // SAFETY: sysconf takes no memory of ours.
        let second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|ticks| *ticks > 0)?;
        let ticks = number(11)? + number(12)? + number(13)? + number(14)?;
        let running = tasks(pid)
            .into_iter()
            .filter(|task| {
                std::fs::read_to_string(format!("/proc/{pid}/task/{task}/stat"))
                    .is_ok_and(|stat| self::fields(&stat).and_then(|fields| fields.first().copied()) == Some("R"))
            })
            .count();

        Some(Process { started: number(19)?, worked: Duration::from_millis(ticks * 1000 / second), running })
    }

    pub(super) fn in_line(pid: i32) -> Duration {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/schedstat")).unwrap_or_default();
        let waited = stat.split_ascii_whitespace().nth(1).and_then(|waited| waited.parse().ok());

        Duration::from_nanos(waited.unwrap_or_default())
    }

    /// The fields of a `stat` file after the program's name, which may hold spaces and parentheses.
    fn fields(stat: &str) -> Option<Vec<&str>> {
        stat.rsplit_once(')').map(|(_, fields)| fields.split_ascii_whitespace().collect())
    }

    fn tasks(pid: i32) -> Vec<i32> {
        std::fs::read_dir(format!("/proc/{pid}/task")).map_or_else(
            |_| Vec::new(),
            |tasks| tasks.filter_map(|task| task.ok()?.file_name().to_str()?.parse().ok()).collect(),
        )
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::time::Duration;

    use super::Process;
    pub(super) use super::unix::*;

    pub(super) fn descendants() -> Vec<i32> {
        let mut found = Vec::new();
        let mut parents = vec![i32::try_from(std::process::id()).unwrap_or_default()];
        let mut children = [0i32; 4096];
        while let Some(parent) = parents.pop() {
            children.fill(0);
            // SAFETY: the buffer is as long as the size given, which the call writes no more than.
            let written = unsafe {
                libc::proc_listchildpids(
                    parent,
                    children.as_mut_ptr().cast(),
                    i32::try_from(size_of_val(&children)).unwrap_or(i32::MAX),
                )
            };
            let written = usize::try_from(written).unwrap_or_default();
            for child in children.iter().take(written).copied().filter(|child| *child > 0) {
                found.push(child);
                parents.push(child);
            }
        }

        found
    }

    pub(super) fn process(pid: i32) -> Option<Process> {
        // SAFETY: zeroes are a value of the structure, and each call writes at most the structure it is given.
        let (usage, task) = unsafe {
            let mut usage: libc::rusage_info_v2 = std::mem::zeroed();
            if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut usage).cast()) != 0 {
                return None;
            }
            let mut task: libc::proc_taskinfo = std::mem::zeroed();
            let size = i32::try_from(size_of::<libc::proc_taskinfo>()).ok()?;
            libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, (&raw mut task).cast(), size);
            (usage, task)
        };
        let worked = usage.ri_user_time + usage.ri_system_time + usage.ri_child_user_time + usage.ri_child_system_time;

        Some(Process {
            started: usage.ri_proc_start_abstime,
            worked: from_ticks(worked)?,
            running: usize::try_from(task.pti_numrunning).unwrap_or_default(),
        })
    }

    pub(super) fn in_line(pid: i32) -> Duration {
        // SAFETY: zeroes are a value of the structure, and the call writes at most the structure it is given.
        let usage = unsafe {
            let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
            if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, (&raw mut usage).cast()) != 0 {
                return Duration::ZERO;
            }
            usage
        };

        // The runnable time counts the time the process ran too.
        let ran = usage.ri_user_time + usage.ri_system_time;

        from_ticks(usage.ri_runnable_time.saturating_sub(ran)).unwrap_or_default()
    }

    /// The time the system's counter of `ticks` is.
    #[expect(deprecated, reason = "libc's mach calls are the ones it has")]
    fn from_ticks(ticks: u64) -> Option<Duration> {
        // SAFETY: the call writes only the structure it is given, and zeroes are a value of it.
        let base = unsafe {
            let mut base: libc::mach_timebase_info = std::mem::zeroed();
            libc::mach_timebase_info(&raw mut base);
            base
        };
        let nanoseconds = u128::from(ticks) * u128::from(base.numer) / u128::from(base.denom.max(1));

        u64::try_from(nanoseconds).ok().map(Duration::from_nanos)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod system {
    use std::time::Duration;

    use super::Process;

    pub(super) fn own_work() -> Duration {
        Duration::ZERO
    }

    pub(super) fn reaped_work() -> Duration {
        Duration::ZERO
    }

    pub(super) fn thread_work() -> Duration {
        Duration::ZERO
    }

    pub(super) fn descendants() -> Vec<i32> {
        Vec::new()
    }

    pub(super) fn in_line(_pid: i32) -> Duration {
        Duration::ZERO
    }

    pub(super) fn process(_pid: i32) -> Option<Process> {
        None
    }

    pub(super) fn stop(_pid: i32) {}

    pub(super) fn kill(_pid: i32) {}
}
