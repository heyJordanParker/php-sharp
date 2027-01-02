//! The law checker: the `sharp-lean` runner and the memory of the runtime library it loads, unpacked from the build Mago
//! embeds into Mago's cache folder once per library source and Lean version.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Output;
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::lock;
use mago_extension_api::ProcessGroup;
use sha2::Digest;
use sha2::Sha256;

/// The library's Lean version, which `.sharp/.lean/lean-toolchain` pins too.
pub(crate) const TOOLCHAIN: &str = include_str!("../lean/lean-toolchain");

/// The library's Lake package, as `crates/sharp-lean/lean/` holds it.
const PACKAGE: [(&str, &str); 12] = [
    ("lakefile.toml", include_str!("../lean/lakefile.toml")),
    ("lean-toolchain", TOOLCHAIN),
    ("image_name.c", include_str!("../lean/image_name.c")),
    ("Sharp/Lean/Imports.lean", include_str!("../lean/Sharp/Lean/Imports.lean")),
    ("Sharp/Lean/Int.lean", include_str!("../lean/Sharp/Lean/Int.lean")),
    ("Sharp/Lean/Interface.lean", include_str!("../lean/Sharp/Lean/Interface.lean")),
    ("Sharp/Lean/Law.lean", include_str!("../lean/Sharp/Lean/Law.lean")),
    ("Sharp/Lean/Map.lean", include_str!("../lean/Sharp/Lean/Map.lean")),
    ("Sharp/Lean/Proof.lean", include_str!("../lean/Sharp/Lean/Proof.lean")),
    ("Sharp/Lean/Steps.lean", include_str!("../lean/Sharp/Lean/Steps.lean")),
    ("Sharp/Lean/String.lean", include_str!("../lean/Sharp/Lean/String.lean")),
    ("Sharp/Lean/Runner.lean", include_str!("../lean/Sharp/Lean/Runner.lean")),
];

/// The processor seconds Lean work may use when Mago runs under no lower limit, as [`processor_seconds`] reads it: far
/// above any real check, so that ordinary load never reaches it. The runner has no limit of its own: each theorem it
/// proves has a time budget of its own.
const PROCESSOR_SECONDS: u64 = 120;

/// How long Lean work writes nothing before Mago reads the processor time its group used, so a burst of output reads it
/// once.
const SETTLE: Duration = Duration::from_millis(100);

/// The runner and the library's memory in a checker's build, as `build.rs` archives them.
const RUNNER: &str = ".lake/build/bin/sharp-lean";
const IMAGE: &str = ".lake/build/bin/library.image";

/// A build of the law checker: the zstd archive of its runner and of the library's memory, and the archive's SHA-256,
/// which names its build.
pub(crate) struct Checker {
    bytes: &'static [u8],
    sha256: &'static str,
}

/// The law checker's build for the platform Mago is built for, which `build.rs` builds with `lake` from `lean/` and
/// hashes, and every build of Mago embeds.
#[allow(clippy::large_include_file)]
pub(crate) const CHECKER: Checker = Checker {
    bytes: include_bytes!(concat!(env!("OUT_DIR"), "/checker.tar.zst")),
    sha256: env!("SHARP_CHECKER_SHA256"),
};

/// No checker, which names the library's package alone, as a law's key reads it.
const NO_CHECKER: Checker = Checker { bytes: &[], sha256: "" };

/// The processor seconds each Lean process may use: `PROCESSOR_SECONDS`, or the lower limit Mago itself runs under, such
/// as one `ulimit -t` set.
pub(crate) fn processor_seconds() -> u64 {
    #[cfg(unix)]
    {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: `limit` is a valid `rlimit` for `getrlimit` to fill.
        if unsafe { libc::getrlimit(libc::RLIMIT_CPU, &raw mut limit) } == 0 {
            return processor_seconds_within(&limit);
        }
    }

    PROCESSOR_SECONDS
}

/// The processor seconds each Lean process may use under the inherited processor-time `limit`: `PROCESSOR_SECONDS`, or
/// its soft limit when lower, kept a second under a finite hard limit.
#[cfg(unix)]
fn processor_seconds_within(limit: &libc::rlimit) -> u64 {
    PROCESSOR_SECONDS.min(limit.rlim_cur).min(below_hard(limit))
}

/// The highest soft limit under `limit` that a process reaches as `SIGXCPU`: a second under a finite hard limit, since
/// Linux sends `SIGKILL`, which the out-of-memory killer sends too, once the soft limit meets the hard one.
#[cfg(unix)]
fn below_hard(limit: &libc::rlimit) -> u64 {
    if limit.rlim_max == libc::RLIM_INFINITY { u64::MAX } else { limit.rlim_max.saturating_sub(1) }
}

/// Whether a Lean process stopped at `processor_seconds()`: `SIGXCPU` ended it, or ended the program `lake env` ran,
/// which `lake env` reports as a `stopped_code`.
pub(crate) fn stopped(status: ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;

        status.signal() == Some(libc::SIGXCPU) || status.code().is_some_and(stopped_code)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        false
    }
}

/// Whether `code` is the exit status Lean reports for a process `SIGXCPU` ended: 128 plus the signal.
fn stopped_code(code: i32) -> bool {
    #[cfg(unix)]
    {
        code == 128 + libc::SIGXCPU
    }
    #[cfg(not(unix))]
    {
        let _ = code;
        false
    }
}

/// How Mago ended Lean work that did not finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// It ran past `processor_seconds()`.
    Processor,
    /// It went `deadline()` without writing and without using processor time: it waited.
    Waited,
}

/// The wall-clock time Lean work may go without writing and without using processor time: four times
/// `processor_seconds()`.
pub(crate) fn deadline() -> Duration {
    Duration::from_secs(processor_seconds().saturating_mul(4))
}

/// Has the process of `command` leave no core dump when `SIGXCPU` ends it at `processor_seconds()`. The system keeps a
/// process that dumps one until the program that collects the dumps has read it all, which on a busy machine takes
/// longer than `deadline()`, so Mago would say the process waited. Linux dumps into such a program whatever the limit
/// is, except for a limit of one byte, which it reads as none.
#[cfg(unix)]
fn dump_no_core(command: &mut Command) {
    use std::os::unix::process::CommandExt;

    // SAFETY: `getrlimit` and `setrlimit` are async-signal-safe, and the closure allocates nothing.
    unsafe {
        command.pre_exec(|| {
            let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::getrlimit(libc::RLIMIT_CORE, &raw mut limit) == 0 {
                limit.rlim_cur = limit.rlim_max.min(1);
                libc::setrlimit(libc::RLIMIT_CORE, &raw const limit);
            }

            Ok(())
        });
    }
}

/// Runs `command` in a process group of its own with `input` on its standard input, and returns how it exited and what
/// it wrote, and whether it wrote nothing and its group used no processor time for `deadline()`, so Mago ended the
/// group. The deadline counts from the last thing it wrote or the last processor time a process of its group used, so
/// a runner that computes never
/// reaches it however little of a core a busy machine gives it, and heartbeats alone bound its proofs, while a Lean
/// that waits does. A signal that ends Mago ends the group too, as it did while the group was Mago's own.
/// An error writing `input` counts only when the command succeeded, since one that fails before it reads its input is
/// reported by how it exited.
pub(crate) fn output_before_deadline(command: &mut Command, input: &[u8]) -> io::Result<(Output, bool)> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    dump_no_core(command);
    let mut group = ProcessGroup::spawn(command)?;
    // A thread writes the input, so a command that never reads it cannot keep Mago from its deadline.
    let mut stdin =
        group.leader().stdin.take().ok_or_else(|| io::Error::other("a law checker process has no input stream"))?;
    let input = input.to_vec();
    let writer = thread::spawn(move || {
        mago_extension_api::process_group::block_sigpipe(&stdin);
        stdin.write_all(&input)
    });
    let output = wait_before_deadline(&mut group, deadline(), &SystemClock, processor_time, ProcessGroup::end)?;
    // Only a command that succeeded must have read its input. The writer to one that failed ends on its own, or never,
    // when a process of the group outlived its end and never reads.
    if output.0.status.success() {
        writer.join().map_err(|_| io::Error::other("a writer of a law checker process panicked"))??;
    }

    Ok(output)
}

/// What `group`'s leader wrote and how it exited, and whether `end` ended the group once its leader wrote nothing and
/// the group used no processor time for `deadline`. The deadline counts from the group's processor time, which it reads
/// once the group has written nothing for [`SETTLE`]: once for each burst of writes, where it read it after each chunk
/// of a runner's line for each module, and on Linux each read lists every process of `/proc`. A process of the group that outlives the end, as one the kernel holds on a
/// stalled disk, keeps the group's pipes open, so the output is what the group wrote before the end, and a leader that
/// still runs counts as ended by SIGKILL, since waiting for it could wait forever. The wait is `clock`'s, which wakes
/// the moment the group writes, and `processor_time` reads the group's processor time, as [`processor_time`] does, so
/// a test of the deadline runs on a `FakeClock` with the processor time it scripts.
fn wait_before_deadline(
    group: &mut ProcessGroup,
    deadline: Duration,
    clock: &impl Clock,
    mut processor_time: impl FnMut(u32) -> Option<u64>,
    mut end: impl FnMut(&mut ProcessGroup) -> io::Result<()>,
) -> io::Result<(Output, bool)> {
    let missing = || io::Error::other("a law checker process has no output stream");
    let leader = group.leader();
    let id = leader.id();
    let (stdout, stderr) = (leader.stdout.take().ok_or_else(missing)?, leader.stderr.take().ok_or_else(missing)?);
    let (wrote, written) = mpsc::channel();
    read_all(stdout, 0, wrote.clone());
    read_all(stderr, 1, wrote);
    let mut streams = [Vec::new(), Vec::new()];
    let mut open = streams.len();
    let mut waited = false;
    let mut used = processor_time(id);
    // Whether `used` was read after the group last wrote.
    let mut read = true;
    while open > 0 {
        match clock.recv_timeout(&written, if read { deadline } else { SETTLE.min(deadline) }) {
            Ok((_, Ok(chunk))) if chunk.is_empty() => open -= 1,
            Ok((stream, Ok(chunk))) => {
                streams[stream].extend_from_slice(&chunk);
                read = false;
            }
            Ok((_, Err(error))) => return Err(error),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("a reader of a law checker process panicked"));
            }
            Err(mpsc::RecvTimeoutError::Timeout) if !read => {
                used = processor_time(id);
                read = true;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let now = processor_time(id);
                if now > used {
                    used = now;
                    continue;
                }
                waited = true;
                match end(group) {
                    Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                        tracing::warn!("The law checker's {error}, so Mago stops waiting for it.");
                        let status = group.leader().try_wait()?.unwrap_or_else(killed);
                        let [stdout, stderr] = streams;

                        return Ok((Output { status, stdout, stderr }, true));
                    }
                    ended => ended?,
                }
            }
        }
    }
    let status = group.leader().wait()?;
    let [stdout, stderr] = streams;

    Ok((Output { status, stdout, stderr }, waited))
}

/// The status of a process that SIGKILL ended.
fn killed() -> ExitStatus {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::from_raw(libc::SIGKILL)
    }
    #[cfg(windows)]
    {
        std::os::windows::process::ExitStatusExt::from_raw(1)
    }
}

/// The processor time the process group `group` leads has used, in its platform's own units, which only compare with
/// each other: each process of the group's own and that of the children it waited for, so the time of a process that
/// ended stays in its parent's. Mago ends the whole group at the deadline, so the group computes while any of its
/// processes does: the leader alone counted a runner's shell as waiting while the program it ran computed, and stopped
/// it at the deadline. It reads the user and system clock ticks of `/proc/<id>/stat` on Linux, and the user and system
/// time of `proc_pid_rusage` on macOS. None where it can't be read, so a group that wrote nothing for the deadline
/// counts as waiting.
fn processor_time(group: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let group = group.to_string();
        let mut used = 0;
        for entry in fs::read_dir("/proc").ok()?.flatten() {
            if !entry.file_name().as_encoded_bytes().iter().all(u8::is_ascii_digit) {
                continue;
            }
            // A process that ended since the listing has no stat.
            let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            // The fields after the parenthesized command name, which may hold spaces: the state first, so the process
            // group is the 3rd, and the user, system, waited-for children's user and children's system times the 12th
            // to the 15th.
            let Some((_, after)) = stat.rsplit_once(')') else {
                continue;
            };
            let fields: Vec<&str> = after.split_whitespace().collect();
            if fields.get(2) == Some(&group.as_str()) {
                used += fields
                    .get(11..15)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|field| field.parse::<u64>().ok())
                    .sum::<u64>();
            }
        }

        Some(used)
    }
    #[cfg(target_os = "macos")]
    {
        // `<sys/proc_info.h>`'s list of the processes of one process group, which libc doesn't name.
        const PROC_PGRP_ONLY: u32 = 2;
        let mut ids: Vec<libc::c_int> = vec![0; 64];
        let listed = loop {
            let size = libc::c_int::try_from(std::mem::size_of_val(ids.as_slice())).ok()?;
            // SAFETY: `ids` is a valid buffer of `size` bytes for `proc_listpids` to fill.
            let filled = unsafe { libc::proc_listpids(PROC_PGRP_ONLY, group, ids.as_mut_ptr().cast(), size) };
            let listed = usize::try_from(filled).ok()? / std::mem::size_of::<libc::c_int>();
            if listed < ids.len() {
                break listed;
            }
            ids.resize(ids.len() * 2, 0);
        };
        let mut used = 0;
        for &id in &ids[..listed] {
            // SAFETY: `rusage_info_v2` is plain data, which zeroes make valid.
            let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
            // SAFETY: `usage` is a valid `rusage_info_v2` for `proc_pid_rusage` to fill at `RUSAGE_INFO_V2`.
            // A process that ended since the listing fails, and counts no more.
            if unsafe { libc::proc_pid_rusage(id, libc::RUSAGE_INFO_V2, (&raw mut usage).cast()) } == 0 {
                used +=
                    usage.ri_user_time + usage.ri_system_time + usage.ri_child_user_time + usage.ri_child_system_time;
            }
        }

        Some(used)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = group;
        None
    }
}

/// Reads `stream` on a thread of its own and sends on `wrote` each chunk it reads with `index`, then an empty chunk
/// at its end, or the error that ends it.
fn read_all(mut stream: impl Read + Send + 'static, index: usize, wrote: mpsc::Sender<(usize, io::Result<Vec<u8>>)>) {
    thread::spawn(move || {
        let mut chunk = [0; 8192];
        loop {
            let read = stream.read(&mut chunk).map(|read| chunk[..read].to_vec());
            let ended = !read.as_ref().is_ok_and(|read| !read.is_empty());
            let _ = wrote.send((index, read));
            if ended {
                return;
            }
        }
    });
}

/// The runner executable in the library's build.
pub(crate) fn runner(library: &Path) -> PathBuf {
    let mut runner = library.join(RUNNER).into_os_string();
    runner.push(std::env::consts::EXE_SUFFIX);

    PathBuf::from(runner)
}

/// A command that runs the runner of `library`, with Lean's task pool held to `threads` threads.
pub(crate) fn runner_command(library: &Path, threads: usize) -> Command {
    let mut command = Command::new(runner(library));
    command.env("LEAN_NUM_THREADS", threads.max(1).to_string());

    command
}

/// Whether `library` holds the runner and the library's memory.
fn is_built(library: &Path) -> bool {
    runner(library).is_file() && library.join(IMAGE).is_file()
}

/// The error of an unpack of the law checker that failed for `failure`, its cause.
fn unbuilt(failure: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("the law checker could not be unpacked into Mago's cache folder: {failure}"))
}

/// The name of the library's build: a hash of each file of `package`, the whole of what the build reads, and of the
/// SHA-256 of `checker`, the build Mago embeds. Its `lean-toolchain` pins the Lean version, so a build of another Lean
/// or of other sources has another name, and a Mago runs no other Mago's checker.
fn key(package: &[(&str, &str)], checker: &Checker) -> String {
    let mut hasher = Sha256::new();
    for (path, source) in package {
        hasher.update(format!("{path}\0{}\0", source.len()));
        hasher.update(source);
    }
    hasher.update(checker.sha256);

    sha256_hex(&hasher.finalize())[..32].to_owned()
}

/// The hash of each file of the library's package, its `lean-toolchain` among them: all of the library a law's proof
/// reads, and so all a law's key needs of it.
pub(crate) fn sources() -> String {
    key(&PACKAGE, &NO_CHECKER)
}

/// The library's build in `lean/` in Mago's cache folder of `environment`, as `built_in` finds it, so the compile runs
/// it with no `lake`. `None` sends the compile to `build`, which reports what failed when Mago's cache folder can't be
/// named.
pub(crate) fn built(environment: &BTreeMap<OsString, OsString>) -> Option<PathBuf> {
    built_in(&cache_root(environment).ok()?.join("lean"), &CHECKER)
}

/// The library's build in `builds` when it is built, from `checker`. A build moves into place whole, so a build found
/// here is never half written.
fn built_in(builds: &Path, checker: &Checker) -> Option<PathBuf> {
    let library = builds.join(key(&PACKAGE, checker));

    is_built(&library).then_some(library)
}

/// Unpacks the library's build into `lean/` in Mago's cache folder of `environment`, as `build_in` does.
pub(crate) fn build(environment: &BTreeMap<OsString, OsString>) -> io::Result<PathBuf> {
    build_in(&cache_root(environment)?.join("lean"), &CHECKER)
}

/// Unpacks `checker`, the build of the library's package, into `<key>.staging` in `builds` and renames it to `<key>`,
/// once per library source and the Lean version it pins, and per `checker`, which `key` names. Builds take turns under
/// an exclusive lock on `build.lock` in `builds`, across threads and processes alike. A build that lost its runner or
/// the library's memory, as a cache cleaner leaves it, is deleted and unpacked again. A finished build deletes every
/// other folder in `builds`: older builds, any staging folder a dead build left, and the Lean an older Mago installed.
pub(crate) fn build_in(builds: &Path, checker: &Checker) -> io::Result<PathBuf> {
    let _lock = lock::exclusive(&builds.join("build.lock"))?;
    if let Some(library) = built_in(builds, checker) {
        return Ok(library);
    }

    let library = builds.join(key(&PACKAGE, checker));
    let staging = library.with_extension("staging");
    for folder in [&library, &staging] {
        remove_folder(folder)?;
    }
    zstd::Decoder::new(checker.bytes).and_then(|bytes| tar::Archive::new(bytes).unpack(&staging)).map_err(unbuilt)?;
    fs::rename(&staging, &library).map_err(unbuilt)?;

    for entry in fs::read_dir(builds).map_err(|error| DatabaseError::io(IOAction::OpenFolder, builds, error))? {
        let old = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, builds, error))?.path();
        if old.is_dir() && old != library {
            fs::remove_dir_all(&old).map_err(|error| DatabaseError::io(IOAction::DeleteFolder, &old, error))?;
        }
    }

    Ok(library)
}

/// The SHA-256 of `bytes` in lowercase hex.
fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// `bytes` in lowercase hex, as an archive's pinned `sha256` is written.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Deletes `folder` and everything in it, if it exists.
fn remove_folder(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(DatabaseError::io(IOAction::DeleteFolder, folder, error).into())
        }
        _ => Ok(()),
    }
}

/// Mago's cache folder in `environment`, the variables of the environment a run reads.
///
/// It is `$XDG_CACHE_HOME/mago`, else `%LOCALAPPDATA%\mago` on Windows, else `Library/Caches/mago` in `$HOME` on macOS
/// and `.cache/mago` in it elsewhere.
///
/// # Errors
///
/// Returns an error when `environment` names neither the cache nor a home folder.
pub fn cache_root(environment: &BTreeMap<OsString, OsString>) -> io::Result<PathBuf> {
    if let Some(cache) = variable(environment, "XDG_CACHE_HOME") {
        return Ok(cache.join("mago"));
    }
    if cfg!(windows)
        && let Some(local) = variable(environment, "LOCALAPPDATA")
    {
        return Ok(local.join("mago"));
    }

    let home = variable(environment, "HOME")
        .ok_or_else(|| io::Error::other("The checker's cache folder needs a home folder"))?;

    Ok(if cfg!(target_os = "macos") { home.join("Library/Caches/mago") } else { home.join(".cache/mago") })
}

/// The folder the variable `name` of `environment` names, unless it is unset or empty.
fn variable(environment: &BTreeMap<OsString, OsString>, name: &str) -> Option<PathBuf> {
    environment.get(OsStr::new(name)).filter(|value| !value.is_empty()).map(PathBuf::from)
}

#[cfg(all(test, unix))]
#[allow(clippy::panic_in_result_fn)]
mod tests {

    use mago_database::clock::FakeClock;
    use mago_database::clock::poll_until;

    use super::*;

    /// A law checker process that outlives Mago's end at the deadline, as one the kernel holds on a stalled disk, keeps
    /// the group's pipes open. The wait still returns what the group wrote before the deadline, as a check the deadline
    /// stopped, with the leader ended by SIGKILL, where the compile failed with the end's error.
    #[test]
    fn a_group_that_outlives_its_end_at_the_deadline_gives_what_it_wrote_as_a_stopped_check() -> io::Result<()> {
        use std::os::unix::process::ExitStatusExt;

        let mut command = Command::new("sh");
        command.args(["-c", "echo 'module 0 Code.App.Shared.Money' >&2; echo answer; exec sleep 2147483647"]);
        let mut group = ProcessGroup::spawn(command.stdout(Stdio::piped()).stderr(Stdio::piped()))?;
        let outlived = |_: &mut ProcessGroup| {
            Err(io::Error::new(io::ErrorKind::TimedOut, "process group 4321 still ran 1000 ms after SIGKILL"))
        };

        let waited =
            wait_before_deadline(&mut group, Duration::from_millis(200), &SystemClock, processor_time, outlived);
        drop(group);
        let (output, waited) = waited?;

        assert_eq!(
            (output.status.signal(), output.stdout.as_slice(), output.stderr.as_slice(), waited),
            (Some(libc::SIGKILL), b"answer\n".as_slice(), b"module 0 Code.App.Shared.Money\n".as_slice(), true)
        );

        Ok(())
    }

    /// Spec section 28: heartbeats alone bound a proof, so a runner that computes past its deadline without writing, as
    /// one on a busy machine does, is not ended there. The deadline counts from the group's last processor time, which
    /// grows on each read here, so the group runs until the clock is three deadlines on, reads the line it waits for,
    /// and gives its answer.
    #[test]
    fn a_group_that_computes_past_its_deadline_without_writing_is_not_ended_and_gives_its_answer() -> io::Result<()> {
        let deadline = Duration::from_secs(8);
        let clock = FakeClock::new();
        let mut command = Command::new("sh");
        command.args(["-c", "read line; echo answer"]);
        let mut group =
            ProcessGroup::spawn(command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()))?;
        let mut stdin = group.leader().stdin.take();
        let mut used = 0;
        let mut wrote = Ok(());
        let computing = |_: u32| {
            used += 1;
            if clock.moved() > deadline * 3
                && let Some(mut stdin) = stdin.take()
            {
                wrote = stdin.write_all(b"go\n");
            }
            Some(used)
        };
        let mut ends = 0;
        let end = |group: &mut ProcessGroup| {
            ends += 1;
            group.end()
        };

        let (output, waited) = wait_before_deadline(&mut group, deadline, &clock, computing, end)?;
        wrote?;

        assert_eq!(
            (output.status.success(), output.stdout.as_slice(), waited, ends),
            (true, b"answer\n".as_slice(), false, 0)
        );
        assert!(clock.moved() > deadline * 3, "the clock moved {:?}", clock.moved());

        Ok(())
    }

    /// Spec section 28: a law checker that waits, writing nothing and using no processor time, is ended a deadline
    /// after it last used processor time. Here its processor time grows until the clock is 8 seconds on and then
    /// stays, so it is ended at 16 seconds, as a stopped check.
    #[test]
    fn a_group_that_stops_computing_is_ended_a_deadline_after_its_last_processor_time() -> io::Result<()> {
        let deadline = Duration::from_secs(8);
        let clock = FakeClock::new();
        let mut command = Command::new("sh");
        command.args(["-c", "exec sleep 2147483647"]);
        let mut group = ProcessGroup::spawn(command.stdout(Stdio::piped()).stderr(Stdio::piped()))?;
        let mut used = 0;
        let computing = |_: u32| {
            if clock.moved() < deadline * 2 {
                used += 1;
            }
            Some(used)
        };
        let mut ended_at = Vec::new();
        // The ended group's pipes close in real time, which the fake clock may pass another deadline in, so the wait
        // may end the group again once only its exited leader is left, which no signal reaches. Only the first end is
        // the one the deadline makes, and it alone signals the group.
        let end = |group: &mut ProcessGroup| {
            ended_at.push(clock.moved());
            if ended_at.len() == 1 { group.end() } else { Ok(()) }
        };

        let (output, waited) = wait_before_deadline(&mut group, deadline, &clock, computing, end)?;

        assert_eq!((output.stdout.as_slice(), waited, ended_at.first()), (b"".as_slice(), true, Some(&(deadline * 2))));

        Ok(())
    }

    /// Spec section 28: the deadline counts from the group's last processor time, which counts every process of the
    /// group, so it grows while a child of the leader computes, as a Lake runner's does.
    #[test]
    fn a_group_s_processor_time_grows_while_a_child_of_its_leader_computes() -> io::Result<()> {
        let mut command = Command::new("sh");
        command.args(["-c", "perl -MTime::HiRes=time -e 'my $end = time + 0.3; 1 while time < $end' & wait"]);
        let mut group = ProcessGroup::spawn(command.stdout(Stdio::null()).stderr(Stdio::null()))?;
        let id = group.leader().id();
        let started = processor_time(id);

        let grew = poll_until(Duration::from_secs(1), || processor_time(id) > started);
        group.end()?;

        assert!(grew, "the group's processor time stayed {started:?}");

        Ok(())
    }

    /// A build is named by every file of the library's package, its `lean-toolchain` among them, so a build of another
    /// Lean or of other sources is never used, and nothing else, such as Mago's own Rust code, names another build.
    #[test]
    fn the_library_build_is_named_by_each_file_of_its_package_and_so_by_its_lean_version() {
        let base = sources();
        assert_eq!(base, key(&PACKAGE, &NO_CHECKER));
        assert_eq!(base.len(), 32);
        let other_lean = PACKAGE
            .map(|(path, source)| (path, if path == "lean-toolchain" { "leanprover/lean4:v4.35.0\n" } else { source }));
        assert_ne!(base, key(&other_lean, &NO_CHECKER));

        for (index, &(path, source)) in PACKAGE.iter().enumerate() {
            let edited = format!("{source}\n");
            let mut package = PACKAGE;
            package[index] = (path, edited.as_str());
            assert_ne!(base, key(&package, &NO_CHECKER), "{path}");
        }
    }

    /// Linux ends a process whose soft limit meets its hard limit with `SIGKILL`, which Mago can't tell from the
    /// out-of-memory killer's, so the soft limit stays a second under a finite hard limit, as a `ulimit -t 60` sets.
    #[test]
    fn the_processor_time_limit_stays_a_second_under_a_finite_hard_limit() {
        let limit = |rlim_cur, rlim_max| libc::rlimit { rlim_cur, rlim_max };

        assert_eq!(processor_seconds_within(&limit(60, 60)), 59);
        assert_eq!(processor_seconds_within(&limit(10, libc::RLIM_INFINITY)), 10);
        assert_eq!(processor_seconds_within(&limit(libc::RLIM_INFINITY, 200)), 120);
        assert_eq!(processor_seconds_within(&limit(libc::RLIM_INFINITY, libc::RLIM_INFINITY)), 120);
    }

    /// The kernel ends a runner at its limit with `SIGXCPU`, and `lake env` reports that of the program it ran as 128 and
    /// the signal. `SIGKILL` is the out-of-memory killer's too, so it is a failure and no stop.
    #[cfg(unix)]
    #[test]
    fn a_runner_ended_by_sigxcpu_or_exiting_as_one_that_was_is_stopped_and_one_killed_is_not() {
        use std::os::unix::process::ExitStatusExt;

        assert!(stopped(ExitStatus::from_raw(libc::SIGXCPU)));
        assert!(stopped(ExitStatus::from_raw((128 + libc::SIGXCPU) << 8)));
        assert!(!stopped(ExitStatus::from_raw(libc::SIGKILL)));
    }

    /// A checker whose runner holds `runner`, as `build.rs` archives the runner and the library's memory and hashes the
    /// archive.
    fn checker(runner: &[u8]) -> io::Result<Checker> {
        let mut bytes = Vec::new();
        let mut tarball = tar::Builder::new(zstd::Encoder::new(&mut bytes, 3)?);
        for (path, content) in [(RUNNER, runner), (IMAGE, b"library".as_slice())] {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            tarball.append_data(&mut header, path, content)?;
        }
        tarball.into_inner()?.finish()?;

        Ok(Checker {
            sha256: Box::leak(sha256_hex(&bytes).into_boxed_str()),
            bytes: Box::leak(bytes.into_boxed_slice()),
        })
    }

    /// A finished build deletes every older folder beside it, the Lean an older Mago installed there among them.
    #[test]
    fn a_build_deletes_the_older_builds_and_the_lean_an_older_mago_installed() -> io::Result<()> {
        let builds = tempfile::tempdir()?;
        fs::create_dir_all(builds.path().join("lean-4.34.1-linux/bin"))?;
        fs::create_dir_all(builds.path().join("0123456789abcdef0123456789abcdef.staging"))?;

        let library = build_in(builds.path(), &checker(b"runner")?)?;

        assert!(runner(&library).is_file());
        assert!(!builds.path().join("lean-4.34.1-linux").exists());
        assert!(!builds.path().join("0123456789abcdef0123456789abcdef.staging").exists());

        Ok(())
    }

    /// A Mago that embeds its checker unpacks it on the first build that proves a law, under the build lock. The build
    /// is named by the checker too, so a Mago never runs another Mago's embedded checker, and a build that lost its
    /// library's memory is unpacked again.
    #[cfg(unix)]
    #[test]
    fn a_build_unpacks_the_embedded_checker_again_when_it_lost_the_library_s_memory() -> io::Result<()> {
        let checker = checker(b"runner")?;
        let builds = tempfile::tempdir()?;

        let library = build_in(builds.path(), &checker)?;

        assert_eq!(library, builds.path().join(key(&PACKAGE, &checker)));
        assert_ne!(key(&PACKAGE, &checker), key(&PACKAGE, &NO_CHECKER), "the build is named by the checker it embeds");
        assert_eq!(fs::read(runner(&library))?, b"runner");
        assert_eq!(built_in(builds.path(), &checker), Some(library.clone()));
        fs::remove_file(library.join(IMAGE))?;
        assert_eq!(built_in(builds.path(), &checker), None);
        assert_eq!(build_in(builds.path(), &checker)?, library);
        assert!(library.join(IMAGE).is_file());

        Ok(())
    }
}
