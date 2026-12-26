//! Time, as PHP#'s `Clock` effect gives it to a program.
//!
//! Code that waits on a deadline reads the clock it is given, so a test of the deadline runs on a [`FakeClock`] it
//! moves by hand and asserts what happens before, at and after the deadline exactly, as `Sharp.Testing.FakeClock` and
//! tokio's paused clock do (#958). A wait for another process's event, which no clock can move, polls it with a
//! ceiling through [`poll_until`].

use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// A clock that code waiting on a deadline reads and sleeps on.
pub trait Clock: Send + Sync {
    /// The instant it is now.
    fn now(&self) -> Instant;

    /// Waits `duration`.
    fn sleep(&self, duration: Duration);

    /// Waits at most `timeout` for the next message of `receiver`, as [`Receiver::recv_timeout`] does, so a wait on
    /// another thread wakes the moment its message arrives, as tokio's paused clock drives its own timers.
    ///
    /// # Errors
    ///
    /// [`RecvTimeoutError::Timeout`] when no message arrived within `timeout`, and
    /// [`RecvTimeoutError::Disconnected`] when every sender is gone.
    fn recv_timeout<T>(&self, receiver: &Receiver<T>, timeout: Duration) -> Result<T, RecvTimeoutError>
    where
        Self: Sized;
}

/// The operating system's monotonic clock, and a sleep of the calling thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the system clock's sleep is the one real sleep, which every wait reaches"
    )]
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn recv_timeout<T>(&self, receiver: &Receiver<T>, timeout: Duration) -> Result<T, RecvTimeoutError> {
        receiver.recv_timeout(timeout)
    }
}

/// A clock that holds a set instant until [`FakeClock::advance`] moves it, and whose sleep moves it by the sleep, as
/// tokio's paused clock advances a sleep at once.
#[derive(Debug)]
pub struct FakeClock {
    started: Instant,
    moved: std::sync::Mutex<Duration>,
}

impl FakeClock {
    /// A clock at the instant it is made.
    #[must_use]
    pub fn new() -> Self {
        Self { started: Instant::now(), moved: std::sync::Mutex::new(Duration::ZERO) }
    }

    /// Moves the clock `duration` forward.
    pub fn advance(&self, duration: Duration) {
        *self.moved.lock().unwrap_or_else(std::sync::PoisonError::into_inner) += duration;
    }

    /// How far the clock has moved since it was made.
    #[must_use]
    pub fn moved(&self) -> Duration {
        *self.moved.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Default for FakeClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.started + self.moved()
    }

    fn sleep(&self, duration: Duration) {
        self.advance(duration);
    }

    /// Takes the message that is already there, or moves the clock by `timeout` when none is, as tokio's paused clock
    /// advances to a timer at once.
    fn recv_timeout<T>(&self, receiver: &Receiver<T>, timeout: Duration) -> Result<T, RecvTimeoutError> {
        receiver.try_recv().map_err(|error| match error {
            std::sync::mpsc::TryRecvError::Empty => {
                self.advance(timeout);

                RecvTimeoutError::Timeout
            }
            std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
        })
    }
}

/// How long a test waits for a watch to report the change it made.
///
/// FSEvents on a loaded Mac can deliver no event for a minute after its stream starts, so a watch hears of the change
/// only from a later cookie, and the test fails with the watch's log in place of holding its job (#1042).
pub const WATCH_DEADLINE: Duration = Duration::from_mins(3);

/// The first and the longest pause between two looks of [`poll_until`].
const FIRST_POLL: Duration = Duration::from_millis(1);
const LONGEST_POLL: Duration = Duration::from_millis(100);

/// Whether `condition` held within `ceiling` of the system clock.
///
/// It looks at once, then after pauses that double up to 100 ms. It waits for an event of another process, which no
/// clock can move, as a process ending or a file it writes, so the ceiling only bounds a failure and asserts nothing
/// about how long the event took.
pub fn poll_until(ceiling: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let clock = SystemClock;
    let started = clock.now();
    let mut pause = FIRST_POLL;
    loop {
        if condition() {
            return true;
        }
        if clock.now().duration_since(started) >= ceiling {
            return false;
        }
        clock.sleep(pause);
        pause = (pause * 2).min(LONGEST_POLL);
    }
}

/// The processor time this process and each child it waited for have used, in user and system mode, as `getrusage`
/// counts it. A platform with no `getrusage` counts none.
#[must_use]
pub fn process_time() -> Duration {
    #[cfg(unix)]
    {
        [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN].into_iter().map(used).sum()
    }
    #[cfg(not(unix))]
    {
        Duration::ZERO
    }
}

/// The processor time the calling thread has used, in user and system mode. A platform with no thread clock counts
/// none.
#[must_use]
pub fn thread_time() -> Duration {
    #[cfg(unix)]
    {
        ThreadClock::of_this_thread().time()
    }
    #[cfg(not(unix))]
    {
        Duration::ZERO
    }
}

/// The CPU clock of one thread, which any thread reads while that thread runs, as PHP's `max_execution_time` counts
/// CPU time rather than wall time.
#[cfg(unix)]
#[derive(Debug, Clone, Copy)]
pub struct ThreadClock(#[cfg(target_os = "macos")] libc::mach_port_t, #[cfg(not(target_os = "macos"))] libc::clockid_t);

#[cfg(unix)]
impl ThreadClock {
    /// The clock of the calling thread.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn of_this_thread() -> Self {
        // SAFETY: `pthread_self` reads the calling thread's own handle and has no precondition.
        let thread = unsafe { libc::pthread_self() };
        // SAFETY: `thread` names the calling thread, which runs, and its port takes no port right.
        Self(unsafe { libc::pthread_mach_thread_np(thread) })
    }

    /// The clock of the calling thread.
    ///
    /// # Panics
    ///
    /// Panics when the system gives the thread no CPU clock.
    #[cfg(not(target_os = "macos"))]
    #[must_use]
    pub fn of_this_thread() -> Self {
        let mut clock: libc::clockid_t = 0;
        // SAFETY: `pthread_self` reads the calling thread's own handle and has no precondition.
        let thread = unsafe { libc::pthread_self() };
        // SAFETY: `thread` names the calling thread, which runs, and `clock` is writable.
        let result = unsafe { libc::pthread_getcpuclockid(thread, &raw mut clock) };
        assert_eq!(result, 0, "the thread's CPU clock could not be read: error {result}");

        Self(clock)
    }

    /// The CPU time the thread has used, in user and system mode.
    ///
    /// # Panics
    ///
    /// Panics when the thread's CPU clock can't be read, as of a thread that ended.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn time(self) -> Duration {
        // SAFETY: `thread_basic_info` is plain integers, which zero fills.
        let mut info: libc::thread_basic_info = unsafe { std::mem::zeroed() };
        let mut count = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: the thread runs while its clock is read, and `info` holds the `count` integers the call writes.
        let result = unsafe {
            libc::thread_info(self.0, libc::THREAD_BASIC_INFO as u32, (&raw mut info).cast(), &raw mut count)
        };
        assert_eq!(result, libc::KERN_SUCCESS, "the thread's CPU time could not be read: error {result}");

        let (user, system) = (info.user_time, info.system_time);
        Duration::new(
            (user.seconds + system.seconds) as u64,
            ((user.microseconds + system.microseconds) * 1_000) as u32,
        )
    }

    /// The CPU time the thread has used, in user and system mode.
    ///
    /// # Panics
    ///
    /// Panics when the thread's CPU clock can't be read, as of a thread that ended.
    #[cfg(not(target_os = "macos"))]
    #[must_use]
    pub fn time(self) -> Duration {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: the thread runs while its clock is read, and `time` is writable.
        let result = unsafe { libc::clock_gettime(self.0, &raw mut time) };
        assert_eq!(result, 0, "the thread's CPU time could not be read: error {result}");

        Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
    }
}

#[cfg(unix)]
fn used(who: libc::c_int) -> Duration {
    // SAFETY: `rusage` is plain data, which zeroes make valid.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid `rusage` for `getrusage` to fill.
    let result = unsafe { libc::getrusage(who, &raw mut usage) };
    assert_eq!(result, 0, "the processor time could not be read: error {result}");

    [usage.ru_utime, usage.ru_stime]
        .into_iter()
        .map(|time| {
            Duration::from_secs(time.tv_sec.unsigned_abs())
                + Duration::from_micros(u64::from(u32::try_from(time.tv_usec).unwrap_or_default()))
        })
        .sum()
}

/// The time of the work [`apart`] counts: of each run that ended, and of each that runs.
struct Apart {
    ended: Duration,
    waited: Duration,
    next: u64,
    #[cfg(unix)]
    running: Vec<(u64, ThreadClock, Duration)>,
}

static APART: Mutex<Apart> = Mutex::new(Apart {
    ended: Duration::ZERO,
    waited: Duration::ZERO,
    next: 0,
    #[cfg(unix)]
    running: Vec::new(),
});

thread_local! {
    static IS_APART: Cell<bool> = const { Cell::new(false) };
}

fn apart_runs() -> MutexGuard<'static, Apart> {
    APART.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work`, whose processor time on the calling thread is a step of its own, which no [`Stopwatch`] open meanwhile
/// counts. Work inside it counts once.
pub fn apart<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(unix)]
    {
        if IS_APART.get() {
            return work();
        }

        let clock = ThreadClock::of_this_thread();
        let since = clock.time();
        let id = {
            let mut runs = apart_runs();
            runs.next += 1;
            let id = runs.next;
            runs.running.push((id, clock, since));
            id
        };
        let _running = Running(id);
        IS_APART.set(true);

        work()
    }
    #[cfg(not(unix))]
    {
        work()
    }
}

/// As [`apart`], of work the run waits for, whose wait the step names too.
pub fn apart_and_waited<T>(work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let used = thread_time();
    let result = apart(work);
    let waited = started.elapsed().saturating_sub(thread_time().saturating_sub(used));
    apart_runs().waited += waited;

    result
}

/// What all the work [`apart`] counts has taken so far, in this process.
#[must_use]
pub fn apart_spent() -> Spent {
    let runs = apart_runs();
    #[cfg(unix)]
    let running = runs.running.iter().map(|(_, clock, since)| clock.time().saturating_sub(*since)).sum();
    #[cfg(not(unix))]
    let running = Duration::ZERO;

    Spent { used: runs.ended + running, waited: runs.waited }
}

/// One run of [`apart`], which ends when it drops, while its thread still runs.
#[cfg(unix)]
struct Running(u64);

#[cfg(unix)]
impl Drop for Running {
    fn drop(&mut self) {
        IS_APART.set(false);
        let mut runs = apart_runs();
        if let Some(place) = runs.running.iter().position(|(id, ..)| *id == self.0) {
            let (_, clock, since) = runs.running.swap_remove(place);
            runs.ended += clock.time().saturating_sub(since);
        }
    }
}

/// The processor time of the process that no work [`apart`] counts took.
fn step_time() -> Duration {
    process_time().saturating_sub(apart_spent().used)
}

/// What a step of the process took from its start: its processor time, and how long it waited.
#[derive(Debug, Clone, Copy)]
pub struct Stopwatch {
    started: Instant,
    used: Duration,
}

impl Stopwatch {
    #[must_use]
    pub fn start() -> Self {
        Self::start_at(Instant::now(), step_time())
    }

    /// As [`Self::start`], of the instant and the processor time a test gives it.
    #[must_use]
    pub fn start_at(started: Instant, used: Duration) -> Self {
        Self { started, used }
    }

    #[must_use]
    pub fn stop(self) -> Spent {
        self.stop_at(Instant::now(), step_time())
    }

    /// As [`Self::stop`], of the instant and the processor time a test gives it. The step waited for the time the
    /// clock passed that no processor time fills.
    #[must_use]
    pub fn stop_at(self, now: Instant, used: Duration) -> Spent {
        let used = used.saturating_sub(self.used);

        Spent { used, waited: now.saturating_duration_since(self.started).saturating_sub(used) }
    }
}

/// The shortest wait a step's time names.
const NAMED_WAIT: Duration = Duration::from_millis(10);

/// The time of one step, as a log names it: `0.05 s`, or `0.05 s, and waited 1.20 s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spent {
    pub used: Duration,
    pub waited: Duration,
}

impl std::fmt::Display for Spent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{:.2} s", self.used.as_secs_f64())?;
        if self.waited >= NAMED_WAIT {
            write!(formatter, ", and waited {:.2} s", self.waited.as_secs_f64())?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn work_apart_is_a_step_of_its_own_while_it_runs_and_after() {
        let spin = |for_at_least| {
            let started = super::thread_time();
            let mut turns = 0u64;
            while super::thread_time() - started < std::time::Duration::from_millis(for_at_least) {
                turns = std::hint::black_box(turns + 1);
            }
        };
        let before = super::apart_spent().used;
        let (running, ran) = std::sync::mpsc::channel();
        let (read, was_read) = std::sync::mpsc::channel();

        std::thread::scope(|scope| {
            scope.spawn(move || {
                super::apart(|| {
                    super::apart(|| spin(20));
                    let _ = running.send(());
                    let _ = was_read.recv();
                });
            });
            let _ = ran.recv();

            assert!(super::apart_spent().used - before >= std::time::Duration::from_millis(19));
            let _ = read.send(());
        });

        let ended = super::apart_spent().used - before;
        assert!(ended >= std::time::Duration::from_millis(19));
        assert!(ended < std::time::Duration::from_millis(39), "work inside apart work counts once: {ended:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_threads_time_counts_its_own_work_and_the_processs_counts_every_threads() {
        let spin = || {
            let started = super::thread_time();
            let mut turns = 0u64;
            while super::thread_time() - started < std::time::Duration::from_millis(20) {
                turns = std::hint::black_box(turns + 1);
            }
        };
        let thread = super::thread_time();
        let process = super::process_time();

        std::thread::scope(|scope| {
            scope.spawn(spin);
            scope.spawn(spin);
        });

        assert!(super::process_time() - process >= std::time::Duration::from_millis(38));
        assert!(super::thread_time() - thread < std::time::Duration::from_millis(20));
    }

    #[test]
    fn a_step_names_its_processor_time_and_a_wait_of_10_ms_or_longer() {
        let started = std::time::Instant::now();
        let watch = super::Stopwatch::start_at(started, std::time::Duration::from_secs(3));
        let after = |millis| {
            let now = started + std::time::Duration::from_millis(millis);

            watch.stop_at(now, std::time::Duration::from_millis(3_050)).to_string()
        };

        assert_eq!(after(59), "0.05 s");
        assert_eq!(after(60), "0.05 s, and waited 0.01 s");
        assert_eq!(after(1_250), "0.05 s, and waited 1.20 s");
        assert_eq!(after(20), "0.05 s", "a step on many threads uses more processor time than the clock passes");
    }

    use super::*;

    /// A fake clock moves only when it is advanced or slept on, by exactly that much.
    #[test]
    fn a_fake_clock_moves_by_each_advance_and_sleep_alone() {
        let clock = FakeClock::new();
        let started = clock.now();

        clock.advance(Duration::from_millis(3));
        clock.sleep(Duration::from_micros(50));

        assert_eq!(clock.now().duration_since(started), Duration::from_micros(3_050));
        assert_eq!(clock.moved(), Duration::from_micros(3_050));
    }

    /// A fake clock's wait on a channel takes the message already there without moving, and moves by the whole timeout
    /// when none is there, as each wait of tokio's paused clock ends at once.
    #[test]
    fn a_fake_clock_moves_by_a_channel_wait_only_when_no_message_is_there() {
        let clock = FakeClock::new();
        let (send, receive) = std::sync::mpsc::channel();
        assert_eq!(send.send(1), Ok(()));

        let taken = clock.recv_timeout(&receive, Duration::from_secs(8));
        let moved_after_message = clock.moved();
        let timed_out = clock.recv_timeout(&receive, Duration::from_secs(8));
        drop(send);
        let ended = clock.recv_timeout(&receive, Duration::from_secs(8));

        assert_eq!(
            (taken, moved_after_message, timed_out, clock.moved(), ended),
            (
                Ok(1),
                Duration::ZERO,
                Err(RecvTimeoutError::Timeout),
                Duration::from_secs(8),
                Err(RecvTimeoutError::Disconnected)
            )
        );
    }

    /// A condition that holds from the start ends the poll at its first look, and one that never holds ends it at its
    /// ceiling with false.
    #[test]
    fn a_poll_ends_when_its_condition_holds_or_at_its_ceiling() {
        let mut looks = 0;
        assert!(poll_until(Duration::from_mins(1), || {
            looks += 1;
            true
        }));
        assert_eq!(looks, 1);

        assert!(!poll_until(Duration::ZERO, || false));
    }
}
