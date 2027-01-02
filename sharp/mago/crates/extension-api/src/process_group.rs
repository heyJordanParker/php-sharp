//! How Mago ends the processes it started when a signal ends Mago.
//!
//! Mago starts some in a process group of their own, so it can end each with every process it started, as the
//! `docker compose` process a `docker compose exec` wrapper starts on the host, or each `lean` a `lake` starts. The
//! group is not Mago's own, so a terminal's Ctrl-C reaches it only through `forward`, which ends every such group on
//! each signal that ends Mago, as the signal ended them while they ran in Mago's group.
//!
//! Mago starts the others, as the app `sharp watch` starts, in its own group, so they can read the terminal. They hear a
//! terminal's signal themselves, but not one sent to Mago alone, so `forward` sends each SIGTERM. Groups exist on macOS
//! and Linux, the platforms PHP# runs on.

use std::io;
use std::process::Child;
use std::process::ChildStdin;
use std::process::Command;
use std::process::ExitStatus;
#[cfg(unix)]
use std::sync::Once;
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
#[cfg(unix)]
use std::sync::atomic::AtomicPtr;
#[cfg(unix)]
use std::sync::atomic::Ordering;
#[cfg(target_os = "macos")]
use std::time::Duration;

#[cfg(target_os = "macos")]
use mago_database::clock::Clock;
#[cfg(target_os = "macos")]
use mago_database::clock::SystemClock;
use mago_database::process;

/// The first and the longest pause before `ProcessGroup::end` signals a group again whose processes still run, as they
/// do until the kernel has ended them.
#[cfg(target_os = "macos")]
const INITIAL_END_POLL_INTERVAL: Duration = Duration::from_micros(50);
#[cfg(target_os = "macos")]
const MAXIMUM_END_POLL_INTERVAL: Duration = Duration::from_millis(1);
/// The longest `ProcessGroup::end` signals a group again whose processes still run. A process that SIGKILL cannot end,
/// as one the kernel holds on a stalled disk, keeps it signalling past this, and it fails with an error that names the
/// group. On the CI Mac beside the workspace's tests, 13,500 ends of a shell and two `sleep`s took at most 753 ms, and
/// 900 ends of a process holding 1 GiB, as a Lean process does, at most 44 ms.
#[cfg(target_os = "macos")]
const END_TIMEOUT: Duration = Duration::from_secs(10);

/// A child process that leads a process group of its own.
///
/// Dropping it ends the group and reaps the leader, unless Mago already waited for the leader, as tokio's
/// `kill_on_drop` does, so a group Mago stops tracking, as a panic stops it, leaves nothing running.
#[derive(Debug)]
pub struct ProcessGroup {
    leader: Child,
    /// The slot that holds the group's id for `forward`.
    #[cfg(unix)]
    slot: &'static Slot,
    /// Why a process of the group outlived an end, which every later end returns at once rather than wait again.
    #[cfg(target_os = "macos")]
    outlived: Option<String>,
}

impl ProcessGroup {
    /// Starts `command` in a process group of its own, which a signal that ends Mago ends too.
    ///
    /// # Errors
    ///
    /// Returns an error if the process cannot be started, or if a signal is ending Mago.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            std::os::unix::process::CommandExt::process_group(command, 0);
            let (leader, slot) = spawn_into_slot(command, |id| -id)?;

            Ok(Self {
                leader,
                slot,
                #[cfg(target_os = "macos")]
                outlived: None,
            })
        }
        #[cfg(not(unix))]
        {
            Ok(Self { leader: process::spawn(command)? })
        }
    }

    /// The process that leads the group, the one `spawn` started.
    pub fn leader(&mut self) -> &mut Child {
        &mut self.leader
    }

    /// Whether the leader has exited, which, unlike `Child::try_wait`, leaves it to be waited for: its id names the
    /// group until then, so `end` stays safe after it.
    #[must_use]
    pub fn leader_exited(&self) -> bool {
        !matches!(self.leader_state(), Ok(false))
    }

    /// Asks the leader where it is, with `SIGUSR2`, which a leader that handles it answers before it ends. `SIGTERM`
    /// stays the program's own. Elsewhere than macOS and Linux, it kills the leader.
    ///
    /// # Errors
    ///
    /// Returns an error if the signal cannot be sent, as once Mago waited for the leader.
    pub fn ask(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            let id = libc::pid_t::try_from(self.leader.id()).map_err(io::Error::other)?;
            // SAFETY: `kill` only sends a signal, to the leader, which is not waited for yet, so its id still names it.
            if self.leader_state().is_err() || unsafe { libc::kill(id, libc::SIGUSR2) } != 0 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        }
        #[cfg(not(unix))]
        {
            self.leader.kill()
        }
    }

    /// Ends the leader and every process of its group with `SIGKILL`, such as the worker a wrapper forked. The leader's
    /// id names the group until Mago waits for the leader, so Mago ends the group before it waits. Elsewhere than macOS
    /// and Linux, it kills the leader alone.
    ///
    /// # Errors
    ///
    /// Returns an error if the signal cannot be sent, as when every process of the group has ended, and on macOS one of
    /// kind `TimedOut` that names the group when a process of it still runs `END_TIMEOUT` after the first signal. Once
    /// an end timed out, each later one that still finds a process of the group returns that error at once.
    pub fn end(&mut self) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            self.end_on(&SystemClock)
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            self.signal_group().map(drop)
        }
        #[cfg(not(unix))]
        {
            self.leader.kill()
        }
    }

    /// [`Self::end`] on macOS, counting `END_TIMEOUT` and pausing between signals on `clock`. macOS gives a process
    /// that a process of the group starts while the signal goes out none of it, so it would live on with what the
    /// group held, as a worker's pipes, and Mago would wait for them to close forever. Linux hands such a process the
    /// signal too.
    #[cfg(target_os = "macos")]
    fn end_on(&mut self, clock: &dyn Clock) -> io::Result<()> {
        let group = self.signal_group()?;
        if let Some(outlived) = &self.outlived {
            return Err(io::Error::new(io::ErrorKind::TimedOut, outlived.clone()));
        }

        signal_until_ended(group, END_TIMEOUT, clock, || signal(group))
            .inspect_err(|error| self.outlived = Some(error.to_string()))
    }

    /// Sends `SIGKILL` to the group once, and returns its id.
    ///
    /// # Errors
    ///
    /// Returns an error if the signal cannot be sent, as when every process of the group has ended.
    #[cfg(unix)]
    fn signal_group(&self) -> io::Result<libc::pid_t> {
        let group = libc::pid_t::try_from(self.leader.id()).map_err(io::Error::other)?;
        if !signal(group) {
            return Err(io::Error::last_os_error());
        }

        Ok(group)
    }

    /// Whether the leader has exited, without waiting for it: an error once Mago waited for it.
    #[cfg(unix)]
    fn leader_state(&self) -> io::Result<bool> {
        // SAFETY: `siginfo_t` is plain data, which zeroes make valid.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `waitid` only fills `info`, and `WNOWAIT` leaves the leader to be waited for.
        if unsafe {
            libc::waitid(libc::P_PID, self.leader.id(), &raw mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT)
        } != 0
        {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: `waitid` filled `info`, whose process id stays 0 while the leader runs.
        Ok(unsafe { info.si_pid() } != 0)
    }

    #[cfg(not(unix))]
    fn leader_state(&self) -> io::Result<bool> {
        Ok(true)
    }
}

/// Sends SIGKILL to the group `group` again while `signal`, which sends it, says a process of the group still ran, for
/// at most `timeout` of `clock`, which it pauses on between signals. `killpg` succeeds while a process of the group
/// still runs, and fails once only exited ones are left.
///
/// # Errors
///
/// Returns an error of kind `TimedOut` that names the group when a process of it still runs after `timeout`.
#[cfg(target_os = "macos")]
fn signal_until_ended(
    group: libc::pid_t,
    timeout: Duration,
    clock: &dyn Clock,
    mut signal: impl FnMut() -> bool,
) -> io::Result<()> {
    let started = clock.now();
    let mut poll_interval = INITIAL_END_POLL_INTERVAL;
    while signal() {
        if clock.now().duration_since(started) >= timeout {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("process group {group} still ran {} ms after SIGKILL", timeout.as_millis()),
            ));
        }
        clock.sleep(poll_interval);
        poll_interval = (poll_interval * 2).min(MAXIMUM_END_POLL_INTERVAL);
    }

    Ok(())
}

#[cfg(unix)]
impl Drop for ProcessGroup {
    /// Ends the group and reaps the leader unless Mago already waited for it, then frees the group's slot, so a signal
    /// no longer ends the group: once the group ends, its id may name another. When a process of the group outlives the
    /// end, the leader is reaped only if it has exited, since waiting for it could wait forever.
    fn drop(&mut self) {
        if self.leader_state().is_ok() {
            let _result = match self.end() {
                Err(error) if error.kind() == io::ErrorKind::TimedOut => self.leader.try_wait().map(drop),
                _ => self.leader.wait().map(drop),
            };
        }
        self.slot.target.store(0, Ordering::SeqCst);
    }
}

/// A process group that a process Mago started makes for it, as the first process of `sharp test` makes one for each copy
/// of itself. That process waits for the group's leader, and Mago only signals the group.
///
/// Dropping it ends the group.
#[cfg(unix)]
#[derive(Debug)]
pub struct CopiedGroup {
    /// The leader's id, from when it started until the process that waits for it did.
    leader: Option<libc::pid_t>,
    /// The slot that holds the group's id for `forward`.
    slot: &'static Slot,
}

#[cfg(unix)]
impl CopiedGroup {
    /// Holds the place of a group Mago is about to ask for, so a signal that ends Mago waits for its id and ends it too.
    ///
    /// # Errors
    ///
    /// Returns an error if a signal is ending Mago.
    pub fn expected() -> io::Result<Self> {
        Ok(Self { leader: None, slot: take_slot()? })
    }

    /// Takes the id of the group's leader.
    pub fn started(&mut self, leader: i32) {
        self.leader = Some(leader);
        fill_slot(self.slot, -leader);
    }

    /// Forgets the group once its leader ended and was waited for, since the id can then name another.
    pub fn ended(&mut self) {
        self.leader = None;
        fill_slot(self.slot, 0);
    }

    /// As [`ProcessGroup::ask`].
    pub fn ask(&self) {
        if let Some(leader) = self.leader {
            // SAFETY: `kill` only sends a signal, to the leader, which no one waited for yet.
            unsafe { libc::kill(leader, libc::SIGUSR2) };
        }
    }

    /// Ends every process of the group with `SIGKILL`.
    pub fn end(&self) {
        if let Some(leader) = self.leader {
            // SAFETY: `killpg` only sends a signal, to the group whose leader no one waited for yet.
            unsafe { libc::killpg(leader, libc::SIGKILL) };
        }
    }
}

#[cfg(unix)]
impl Drop for CopiedGroup {
    fn drop(&mut self) {
        self.end();
        self.ended();
    }
}

/// A child process in Mago's own process group, which on a terminal's foreground group can read what the user types.
///
/// Dropping it kills and reaps the process, unless Mago already waited for it.
#[derive(Debug)]
pub struct ForegroundProcess {
    child: Child,
    /// The slot that holds the process's id for `forward`, until Mago waits for the process.
    #[cfg(unix)]
    slot: Option<&'static Slot>,
}

impl ForegroundProcess {
    /// Starts `command` in Mago's process group. A signal that ends Mago sends the process SIGTERM.
    ///
    /// # Errors
    ///
    /// Returns an error if the process cannot be started, or if a signal is ending Mago.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let (child, slot) = spawn_into_slot(command, |id| id)?;

            Ok(Self { child, slot: Some(slot) })
        }
        #[cfg(not(unix))]
        {
            Ok(Self { child: process::spawn(command)? })
        }
    }

    /// Waits for the process to exit, after which a signal that ends Mago no longer reaches it.
    ///
    /// # Errors
    ///
    /// Returns the error waiting for the process returns.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = self.child.wait()?;
        #[cfg(unix)]
        if let Some(slot) = self.slot.take() {
            slot.target.store(0, Ordering::SeqCst);
        }

        Ok(status)
    }
}

impl Drop for ForegroundProcess {
    fn drop(&mut self) {
        // The slot is freed before the wait, after which the process's id may name another.
        #[cfg(unix)]
        if let Some(slot) = self.slot.take() {
            slot.target.store(0, Ordering::SeqCst);
        }
        // Both do nothing for a process Mago already waited for.
        let _killed = self.child.kill();
        let _waited = self.child.wait();
    }
}

/// Makes each signal that ends Mago end every process it started, and SIGINT and SIGTERM end Mago with exit code 0, as
/// `dotnet watch` ends on them, for a command that runs until it is stopped.
pub fn exit_successfully_on_stop() {
    #[cfg(unix)]
    {
        EXITS_SUCCESSFULLY.store(true, Ordering::SeqCst);
        forward_signals();
    }
}

/// Starts `command`, and holds in a slot what `target` names for `forward` to signal, from its process id: the id
/// itself, or its negation for the group it leads.
#[cfg(unix)]
fn spawn_into_slot(
    command: &mut Command,
    target: impl Fn(libc::pid_t) -> libc::pid_t,
) -> io::Result<(Child, &'static Slot)> {
    let slot = take_slot()?;
    let spawned = process::spawn(command);
    fill_slot(slot, spawned.as_ref().ok().and_then(|child| libc::pid_t::try_from(child.id()).ok()).map_or(0, target));

    Ok((spawned?, slot))
}

/// A slot for a process that is about to start, for which a signal that ends Mago then waits.
///
/// # Errors
///
/// Returns an error if a signal is ending Mago.
#[cfg(unix)]
fn take_slot() -> io::Result<&'static Slot> {
    forward_signals();
    let slot = Slot::take();
    // A signal that arrived before the slot held `STARTING` waited for no process, so it is ending Mago. Starting one
    // now would only leave it behind.
    let signal = PENDING.load(Ordering::SeqCst);
    if signal != 0 {
        slot.target.store(0, Ordering::SeqCst);
        forward(signal);
        return Err(io::Error::other("a signal is ending Mago"));
    }

    Ok(slot)
}

/// Gives `slot` what `forward` is to signal, or 0 for nothing.
#[cfg(unix)]
fn fill_slot(slot: &Slot, target: libc::pid_t) {
    // `forward` writes `PENDING` before it reads the slots, and this thread writes its slot before it reads `PENDING`,
    // so at least one of them signals the process for a signal that arrived while it started.
    slot.target.store(target, Ordering::SeqCst);
    let signal = PENDING.load(Ordering::SeqCst);
    if signal != 0 {
        forward(signal);
    }
}

/// Sends `SIGKILL` to the group `group`, and whether a process of it still ran: `killpg` succeeds while one does, and
/// fails once only exited ones are left.
#[cfg(unix)]
fn signal(group: libc::pid_t) -> bool {
    // SAFETY: `killpg` only sends a signal, to the group the leader leads since it started with `process_group(0)`. The
    // leader is not waited for yet, so its id still names the group.
    let sent = unsafe { libc::killpg(group, libc::SIGKILL) } == 0;
    #[cfg(test)]
    let sent = sent || unending(group);

    sent
}

/// The groups a test says SIGKILL cannot end, as the kernel cannot end a process it holds on a stalled disk.
#[cfg(all(test, unix))]
pub(crate) static UNENDING: std::sync::Mutex<Vec<libc::pid_t>> = std::sync::Mutex::new(Vec::new());

/// Whether a test said SIGKILL cannot end `group`, which `end` then finds running.
#[cfg(all(test, unix))]
fn unending(group: libc::pid_t) -> bool {
    UNENDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&group)
}

/// Makes the calling thread's writes to `stdin`, a child's standard input, fail with `ErrorKind::BrokenPipe` once the
/// child has ended, rather than raise SIGPIPE.
///
/// Mago takes SIGPIPE's default action, which ends it, so `mago … | head` ends quietly, and a write to a child that
/// ended would end Mago with it. Each thread that writes a child's stdin calls this before its first write. Linux raises
/// SIGPIPE on the thread that wrote, so there this blocks SIGPIPE on the calling thread. macOS raises it on the whole
/// process unless the pipe says otherwise, so there this marks the pipe.
pub fn block_sigpipe(stdin: &ChildStdin) {
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;

        /// `F_SETNOSIGPIPE`, which `libc` does not define: `#define F_SETNOSIGPIPE 73` in the macOS SDK's
        /// `usr/include/sys/fcntl.h`.
        const F_SETNOSIGPIPE: libc::c_int = 73;
        // SAFETY: `fcntl` only sets a flag of the pipe `stdin` holds open.
        unsafe { libc::fcntl(stdin.as_raw_fd(), F_SETNOSIGPIPE, 1) };
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = stdin;
        // SAFETY: `sigset_t` is plain data, which zeroes make valid.
        let mut signals: libc::sigset_t = unsafe { std::mem::zeroed() };
        // SAFETY: `sigemptyset` only writes the set it is given.
        unsafe { libc::sigemptyset(&raw mut signals) };
        // SAFETY: `sigaddset` only writes the set it is given.
        unsafe { libc::sigaddset(&raw mut signals, libc::SIGPIPE) };
        // SAFETY: `pthread_sigmask` only adds `signals` to the calling thread's mask.
        unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, std::ptr::null_mut()) };
    }
    #[cfg(not(unix))]
    let _ = stdin;
}

/// What a slot holds while its process starts, before its id is known.
#[cfg(unix)]
const STARTING: libc::pid_t = -1;

/// One process `forward` ends: its id, the negated id of the group it leads, `STARTING`, or 0 while no process holds the
/// slot.
#[cfg(unix)]
#[derive(Debug)]
struct Slot {
    target: AtomicI32,
    /// The slot added before this one.
    next: Option<&'static Slot>,
}

/// The slot added last. A slot is never freed, only reused, so `forward` can walk the slots whenever a signal arrives,
/// and there are as many as the most processes Mago ran at once.
#[cfg(unix)]
static SLOTS: AtomicPtr<Slot> = AtomicPtr::new(std::ptr::null_mut());

/// The signal `forward` received, which `ProcessGroup::spawn` passes back to it once the process it started is known: a
/// signal can reach any of Mago's threads while one of them spawns.
#[cfg(unix)]
static PENDING: AtomicI32 = AtomicI32::new(0);

#[cfg(unix)]
impl Slot {
    /// The slot added last, from which `next` reaches every other.
    fn last() -> Option<&'static Self> {
        // SAFETY: `SLOTS` holds null or a slot `take` leaked, which is never freed.
        unsafe { SLOTS.load(Ordering::SeqCst).as_ref() }
    }

    /// A free slot, which then holds `STARTING`, or a new one when every slot holds a process.
    fn take() -> &'static Self {
        let mut slot = Self::last();
        while let Some(free) = slot {
            if free.target.compare_exchange(0, STARTING, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                return free;
            }
            slot = free.next;
        }

        let added = Box::into_raw(Box::new(Self { target: AtomicI32::new(STARTING), next: None }));
        let mut last = SLOTS.load(Ordering::SeqCst);
        loop {
            // SAFETY: `last` is null or a slot this function leaked, which is never freed.
            let next = unsafe { last.as_ref() };
            // SAFETY: no other thread reads `added` before the exchange below publishes it.
            unsafe { (*added).next = next };
            match SLOTS.compare_exchange(last, added, Ordering::SeqCst, Ordering::SeqCst) {
                // SAFETY: `added` came from `Box::into_raw`, and a slot is never freed.
                Ok(_) => return unsafe { &*added },
                Err(actual) => last = actual,
            }
        }
    }
}

/// The signals `exit_successfully_on_stop` makes end Mago with exit code 0.
#[cfg(unix)]
static EXITS_SUCCESSFULLY: AtomicBool = AtomicBool::new(false);

/// On each signal that ends Mago from a terminal or `kill`, which Mago does not ignore, ends every process a slot holds,
/// then ends Mago with it as before.
#[cfg(unix)]
fn forward_signals() {
    static FORWARDING: Once = Once::new();
    FORWARDING.call_once(|| {
        for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGHUP, libc::SIGTERM] {
            // SAFETY: `sigaction` is plain data, which zeroes make valid.
            let mut previous: libc::sigaction = unsafe { std::mem::zeroed() };
            // SAFETY: `sigaction` only reads the handler of `signal` into `previous`.
            if unsafe { libc::sigaction(signal, std::ptr::null(), &raw mut previous) } != 0
                || previous.sa_sigaction != libc::SIG_DFL
            {
                continue;
            }
            // SAFETY: as for `previous`.
            let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
            // `sigaction` takes the handler as its address.
            #[allow(clippy::fn_to_numeric_cast_any)]
            let handler = forward as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_sigaction = handler;
            // SAFETY: `action` is a valid `sigaction`, and `forward` is async-signal-safe.
            unsafe { libc::sigaction(signal, &raw const action, std::ptr::null_mut()) };
        }
    });
}

/// Ends every group a slot holds with `SIGKILL`, as `ProcessGroup::end` does, so no process of them dumps a core on
/// `SIGQUIT`, and sends each process of Mago's own group SIGTERM, so it can still shut down. It then gives `signal` its
/// default action, which ends Mago, and raises it again, or exits with code 0 after `exit_successfully_on_stop`. While a
/// process starts, it records `signal` in `PENDING` and leaves the end to the spawning thread, which sends `signal` on
/// once the process is known. The handler stays until then, so a signal that comes twice, as one a terminal's user
/// repeats or one a group and its leader both pass on, never ends Mago before the process it is starting.
#[cfg(unix)]
extern "C" fn forward(signal: libc::c_int) {
    PENDING.store(signal, Ordering::SeqCst);
    let mut starting = false;
    let mut slot = Slot::last();
    while let Some(held) = slot {
        match held.target.load(Ordering::SeqCst) {
            0 => {}
            STARTING => starting = true,
            target => {
                // SAFETY: `kill` is async-signal-safe.
                unsafe { libc::kill(target, if target < 0 { libc::SIGKILL } else { libc::SIGTERM }) };
            }
        }
        slot = held.next;
    }
    if starting {
        return;
    }
    if EXITS_SUCCESSFULLY.load(Ordering::SeqCst) && (signal == libc::SIGINT || signal == libc::SIGTERM) {
        // SAFETY: `_exit` is async-signal-safe.
        unsafe { libc::_exit(0) };
    }
    // SAFETY: `signal` and `raise` are async-signal-safe.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

#[cfg(all(test, target_os = "macos"))]
#[allow(clippy::expect_used)]
mod tests {
    use mago_database::clock::FakeClock;
    use mago_database::clock::poll_until;

    use super::*;

    /// A process that SIGKILL cannot end keeps `signal` saying a process of the group runs, and the end stops at its
    /// first look past its timeout, with the group's id. The pauses double from 50 µs to 1 ms, so the looks come at
    /// 1.55 ms and every 1 ms after, and a 20 ms timeout stops the end at its look at 20.55 ms.
    #[test]
    fn a_group_whose_process_never_ends_stops_its_end_at_the_timeout_and_names_the_group() {
        let clock = FakeClock::new();

        let error = signal_until_ended(4321, Duration::from_millis(20), &clock, || true)
            .expect_err("the end should stop at its timeout");

        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(error.to_string(), "process group 4321 still ran 20 ms after SIGKILL");
        assert_eq!(clock.moved(), Duration::from_micros(20_550));
    }

    /// A group whose last process has ended by the end's last look before its timeout, at 19.55 ms of a 20 ms timeout,
    /// ends without an error at that look.
    #[test]
    fn a_group_that_ends_by_the_last_look_before_its_timeout_ends_at_that_look() {
        let clock = FakeClock::new();
        let last_look = Duration::from_micros(19_550);

        signal_until_ended(4321, Duration::from_millis(20), &clock, || clock.moved() < last_look)
            .expect("the group should end before its timeout");

        assert_eq!(clock.moved(), last_look);
    }

    /// A group whose end timed out answers each later end at once with the same error, and dropping it reaps a leader
    /// that has exited, so the leader is no zombie for as long as Mago runs.
    #[test]
    fn a_group_that_outlived_its_end_ends_again_at_once_and_its_drop_reaps_an_exited_leader() {
        let mut group = ProcessGroup::spawn(&mut Command::new("true")).expect("true should start");
        assert!(poll_until(Duration::from_mins(1), || group.leader_exited()), "true should exit");
        let id = libc::pid_t::try_from(group.leader().id()).expect("a process id fits a pid_t");
        UNENDING.lock().expect("no test panics with the list held").push(id);
        let clock = FakeClock::new();

        let first = group.end_on(&clock).expect_err("the end should time out");
        let timed_out_at = clock.moved();
        let again = group.end_on(&clock).expect_err("the end should time out again");
        drop(group);
        UNENDING.lock().expect("no test panics with the list held").retain(|unending| *unending != id);

        assert_eq!(first.kind(), io::ErrorKind::TimedOut);
        assert_eq!(timed_out_at, Duration::from_micros(10_000_550), "the first end stops at its look past END_TIMEOUT");
        assert_eq!((again.kind(), again.to_string()), (first.kind(), first.to_string()));
        assert_eq!(clock.moved(), timed_out_at, "the second end answers without a pause");
        // SAFETY: `siginfo_t` is plain data, which zeroes make valid, and `waitid` only fills it.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: as for `info`; `WNOWAIT` leaves a leader that is still there to be waited for.
        let waited = unsafe {
            libc::waitid(libc::P_PID, id.cast_unsigned(), &raw mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT)
        };
        assert_eq!(
            (waited, io::Error::last_os_error().raw_os_error()),
            (-1, Some(libc::ECHILD)),
            "the dropped group's leader should be reaped"
        );
    }
}
