#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a test stops at the first thing that fails")]

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use sharp_runtime::terminal::Start;
use sharp_runtime::terminal::TerminalProcess;
use sharp_runtime::terminal::keeper::KEPT;
use sharp_runtime::terminal::modes::Modes;

/// The longest a test waits for a program, well past what each takes.
const LONG: Option<Duration> = Some(Duration::from_secs(20));

fn shell(script: &str) -> Start {
    Start { command: ["sh", "-c", script].map(|word| word.as_bytes().to_vec()).to_vec(), ..Start::default() }
}

/// A path to keep a program at, in a folder of this test's own.
fn kept_at(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("sharp-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();

    folder.join("kept")
}

/// Reads until the output holds `text`, and gives all that was read.
fn until(program: &mut TerminalProcess, text: &str) -> String {
    let mut seen = Vec::new();
    while !String::from_utf8_lossy(&seen).contains(text) {
        let Some(piece) = program.read().unwrap() else {
            panic!("the program ended before it wrote {text:?}: {:?}", String::from_utf8_lossy(&seen));
        };
        seen.extend(piece);
    }

    String::from_utf8_lossy(&seen).into_owned()
}

fn rest(program: &mut TerminalProcess) -> String {
    let mut seen = Vec::new();
    while let Some(piece) = program.read().unwrap() {
        seen.extend(piece);
    }

    String::from_utf8_lossy(&seen).into_owned()
}

fn attach(path: &Path) -> TerminalProcess {
    TerminalProcess::attach(path).unwrap().expect("a program is kept there")
}

#[test]
fn a_program_finds_a_terminal_of_80_by_24_that_can_be_resized() {
    let mut program = TerminalProcess::start(&shell("tty; stty size; read line; stty size; exit 7"), None).unwrap();

    let first = until(&mut program, "24 80");
    program.resize(100, 30).unwrap();
    program.write(b"\r").unwrap();

    assert!(first.contains("/dev/"), "{first}");
    assert!(until(&mut program, "30 100").contains("30 100"));
    let status = program.wait(LONG).unwrap().unwrap();
    assert_eq!(libc::WEXITSTATUS(status), 7);
    rest(&mut program);
}

#[test]
fn a_program_can_open_the_terminal_it_runs_in() {
    let command = ["dd", "if=/dev/tty", "of=/dev/null", "count=0"].map(|word| word.as_bytes().to_vec()).to_vec();

    let mut program = TerminalProcess::start(&Start { command, ..Start::default() }, None).unwrap();

    let status = program.wait(LONG).unwrap().unwrap();
    assert_eq!(libc::WEXITSTATUS(status), 0, "{}", rest(&mut program));
}

#[test]
fn a_program_is_given_no_other_file_that_is_open() {
    let file = std::fs::File::open("/dev/null").unwrap();
    // A copy far above what the program opens itself, which stays open in a program started without care.
    // SAFETY: the call copies a descriptor this test holds.
    let copy = unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&file), libc::F_DUPFD, 200) };
    assert!(copy >= 200);
    let script = format!("if [ -e /dev/fd/{copy} ]; then echo given; else echo kept; fi");

    let mut program = TerminalProcess::start(&shell(&script), None).unwrap();

    assert!(until(&mut program, "\n").starts_with("kept"));
    // SAFETY: the copy is this test's own.
    unsafe { libc::close(copy) };
}

#[test]
fn a_missing_program_and_a_missing_folder_are_named() {
    let missing = Start { command: vec![b"no-such-program".to_vec()], ..Start::default() };
    let mut nowhere = shell("true");
    nowhere.setting.folder = Some(b"/no/such/folder".to_vec());

    for kept in [None, Some(kept_at("missing"))] {
        let program = TerminalProcess::start(&missing, kept.as_deref()).unwrap_err().to_string();
        let folder = TerminalProcess::start(&nowhere, kept.as_deref()).unwrap_err().to_string();

        assert!(program.contains("no-such-program"), "{program}");
        assert!(folder.contains("/no/such/folder"), "{folder}");
        assert!(kept.is_none_or(|path| !path.exists()));
    }
}

#[test]
fn a_wait_gives_up_at_its_timeout_and_kill_ends_the_whole_session() {
    let mut program = TerminalProcess::start(&shell("sleep 30 & echo $!; wait"), None).unwrap();
    let child: i32 = until(&mut program, "\n").trim().parse().unwrap();

    assert_eq!(program.wait(Some(Duration::from_millis(50))).unwrap(), None);
    program.kill().unwrap();

    let status = program.wait(LONG).unwrap().unwrap();
    assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
    assert_eq!(rest(&mut program), "");
    // SAFETY: the call takes two numbers. A process that ended and waits to be waited for still has its id.
    let gone = || unsafe { libc::kill(child, 0) } != 0;
    let ended = || std::fs::read_to_string(format!("/proc/{child}/stat")).is_ok_and(|stat| stat.contains(") Z"));
    let started = std::time::Instant::now();
    while !gone() && !ended() {
        assert!(started.elapsed() < Duration::from_secs(20), "the program's child still runs");
        std::thread::yield_now();
    }
}

#[test]
fn a_kept_program_outlives_the_app_and_gives_the_next_one_what_nobody_read() {
    let path = kept_at("outlives");
    let script = "echo ready; read line; echo unread $line; read line; exit 9";
    let mut first = TerminalProcess::start(&shell(script), Some(&path)).unwrap();
    until(&mut first, "ready");
    first.write(b"output\r").unwrap();
    drop(first);

    let mut second = attach(&path);
    until(&mut second, "unread output");
    second.write(b"\r").unwrap();

    let status = second.wait(LONG).unwrap().unwrap();
    assert_eq!(libc::WEXITSTATUS(status), 9);
    rest(&mut second);
    while path.exists() {
        std::thread::yield_now();
    }
    assert!(TerminalProcess::attach(&path).unwrap().is_none());
}

#[test]
fn a_program_that_ended_with_no_app_attached_keeps_its_exit_code_for_the_next() {
    let path = kept_at("ended");
    let mut first = TerminalProcess::start(&shell("echo ready; read line; echo last; exit 5"), Some(&path)).unwrap();
    until(&mut first, "ready");
    first.write(b"\r").unwrap();
    drop(first);

    let mut second = attach(&path);

    let seen = rest(&mut second);
    assert!(seen.contains("last"), "{seen:?} {:?}", second.wait(LONG));
    assert_eq!(libc::WEXITSTATUS(second.wait(LONG).unwrap().unwrap()), 5);
}

#[test]
fn the_newest_attach_takes_the_program_over() {
    let path = kept_at("takes-over");
    let mut first = TerminalProcess::start(&shell("echo ready; read line; echo got $line"), Some(&path)).unwrap();
    until(&mut first, "ready");

    let mut second = attach(&path);

    assert_eq!(rest(&mut first).trim(), "");
    assert!(first.write(b"x").unwrap_err().to_string().contains("took"));
    assert!(first.wait(LONG).unwrap_err().to_string().contains("took"));
    second.write(b"it\r").unwrap();
    until(&mut second, "got it");
    second.wait(LONG).unwrap();
}

#[test]
fn a_path_holds_one_program() {
    let path = kept_at("one");
    let mut first = TerminalProcess::start(&shell("read line"), Some(&path)).unwrap();

    let refused = TerminalProcess::start(&shell("true"), Some(&path)).unwrap_err().to_string();

    assert!(refused.contains("another program is kept there"), "{refused}");
    let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);
    first.kill().unwrap();
    first.wait(LONG).unwrap();
}

#[test]
fn a_program_that_nobody_reads_never_stops_and_the_newest_output_stays() {
    let path = kept_at("newest");
    let done = path.with_file_name("done");
    let flood =
        format!("read line; head -c 3000000 /dev/zero | tr '\\0' a; echo end; : > {}; read line", done.display(),);
    let mut first = TerminalProcess::start(&shell(&flood), Some(&path)).unwrap();
    first.write(b"\r").unwrap();
    drop(first);
    let started = std::time::Instant::now();

    // The program writes all it has with no app attached.
    while !done.exists() {
        assert!(started.elapsed() < Duration::from_secs(20), "the program stopped");
        std::thread::yield_now();
    }
    let mut next = attach(&path);
    let kept = until(&mut next, "end");

    assert!((KEPT - 70_000..=KEPT).contains(&kept.len()), "{}", kept.len());
    next.kill().unwrap();
    next.wait(LONG).unwrap();
}

#[test]
fn a_killed_keeper_is_replaced_and_the_program_goes_on() {
    let path = kept_at("killed");
    let script = "echo keeper $PPID; read line; echo got $line; read line; echo again $line; exit 3";
    let mut app = TerminalProcess::start(&shell(script), Some(&path)).unwrap();
    let keeper: i32 = until(&mut app, "\n").trim().rsplit(' ').next().unwrap().parse().unwrap();

    // SAFETY: the call takes two numbers: the keeper this test started.
    assert_eq!(unsafe { libc::kill(keeper, libc::SIGKILL) }, 0);
    // A wait reads the keeper's socket, so it finds the keeper gone and starts another.
    assert_eq!(app.wait(Some(Duration::from_millis(500))).unwrap(), None);
    app.write(b"one\r").unwrap();
    until(&mut app, "got one");
    drop(app);
    let mut next = attach(&path);
    next.write(b"two\r").unwrap();
    until(&mut next, "again two");

    let lost = next.wait(LONG).unwrap_err().to_string();
    assert!(lost.contains("exit code is lost"), "{lost}");
}

#[test]
fn a_kept_program_has_its_modes_on_after_an_attach_and_is_answered_with_no_app() {
    let path = kept_at("modes");
    // Without an echo, what the program reads is what the terminal answered.
    let script = "stty raw -echo; printf '\\033[?1000h\\033[>5u\\033[?u\\033[c'; \
                  head -c 14 | od -An -c | tr -d ' \\n'; printf ' end'; read line";
    let mut first = TerminalProcess::start(&shell(script), Some(&path)).unwrap();
    let seen = until(&mut first, " end");
    drop(first);

    let mut second = attach(&path);
    let replayed = String::from_utf8(second.read().unwrap().unwrap()).unwrap();

    assert!(seen.contains("033[?5u033[?62;22c"), "{seen}");
    assert!(!seen.contains("\x1b[c") && !seen.contains("\x1b[?u"), "{seen:?}");
    assert_eq!(replayed, "\x1b[?1000h\x1b[>5u");
    second.kill().unwrap();
    second.wait(LONG).unwrap();
}

#[test]
fn an_app_of_another_build_turns_the_keeper_into_it() {
    let path = kept_at("update");
    let script = "echo keeper $PPID; read line; echo got $line; exit 4";
    let mut app = TerminalProcess::start(&shell(script), Some(&path)).unwrap();
    let keeper: i32 = until(&mut app, "\n").trim().rsplit(' ').next().unwrap().parse().unwrap();
    drop(app);
    let newer = path.with_file_name("newer");
    std::fs::copy(std::env::current_exe().unwrap(), &newer).unwrap();

    let started = std::time::Instant::now();
    // Linux runs no file that is still open to be written, as a test that starts a program meanwhile holds it.
    let status = loop {
        let ran = std::process::Command::new(&newer)
            .args(["--exact", "terminal::the_other_build", "--ignored"])
            .env("SHARP_TEST_KEPT", &path)
            .env("SHARP_TEST_KEEPER", keeper.to_string())
            .arg0("newer")
            .output();
        match ran {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                assert!(started.elapsed() < Duration::from_secs(20), "{error}");
                std::thread::yield_now();
            }
            ran => break ran.unwrap(),
        }
    };

    assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stdout));
    while path.exists() {
        std::thread::yield_now();
    }
}

/// The app of another build, which [`an_app_of_another_build_turns_the_keeper_into_it`] runs.
#[test]
#[ignore = "it runs as the other build of the test above"]
fn the_other_build() {
    let path = PathBuf::from(std::env::var_os("SHARP_TEST_KEPT").unwrap());
    let keeper = std::env::var("SHARP_TEST_KEEPER").unwrap();
    let mut app = attach(&path);
    app.write(b"newer\r").unwrap();
    until(&mut app, "got newer");

    // The keeper's process is the same one, and runs this file now.
    #[cfg(target_os = "linux")]
    assert_eq!(std::fs::read_link(format!("/proc/{keeper}/exe")).unwrap(), std::env::current_exe().unwrap());
    assert!(!keeper.is_empty());
    assert_eq!(libc::WEXITSTATUS(app.wait(LONG).unwrap().unwrap()), 4);
}

#[test]
fn a_sequence_cut_in_two_is_noted_and_each_mode_keeps_its_last_setting() {
    let mut modes = Modes::default();

    let first = modes.take(b"a\x1b[?10");
    let second = modes.take(b"49h\x1b[31mb\x1b[?25l\x1b[?1049l\x1b[?25h\x1b[c");
    modes.take(b"\x1b[>1u\x1b[>7u\x1b[<u\x1b[=4;2u");

    assert_eq!(first.output, b"a");
    assert_eq!(second.output, b"\x1b[?1049h\x1b[31mb\x1b[?25l\x1b[?1049l\x1b[?25h");
    assert_eq!(second.answers, b"\x1b[?62;22c");
    assert_eq!(modes.replay(), b"\x1b[?1049l\x1b[?25h\x1b[>5u");
}
