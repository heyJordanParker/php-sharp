use std::fs;
use std::io::Read;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::time::Duration;
use std::time::Instant;

use mago_database::clock::poll_until;
use mago_database::process;
use mago_session::folder;
use mago_session::folder::Connected;
use mago_session::folder::Wanted;

use crate::Echo;
use crate::Shared;

const MINUTE: Duration = Duration::from_mins(1);

/// How long a step of the session's thread may take before the test fails.
const STEP: Duration = Duration::from_secs(10);

/// The session of a temporary folder on a thread, which looks at its clock only when the test says so.
struct Serving {
    folder: tempfile::TempDir,
    echo: Arc<Echo>,
    now: Arc<Mutex<Instant>>,
    /// How often the session has read its clock.
    reads: Arc<AtomicUsize>,
    look: Sender<()>,
    looked: Receiver<()>,
    /// What the session's thread waits and reports by, until the first command starts it.
    start: Mutex<Option<(Receiver<()>, Sender<()>)>>,
    started: Mutex<usize>,
}

impl Serving {
    fn new() -> Self {
        let (look, asked_to_look) = mpsc::channel();
        let (report, looked) = mpsc::channel();

        Self {
            folder: tempfile::tempdir().unwrap(),
            echo: Arc::new(Echo::default()),
            now: Arc::new(Mutex::new(Instant::now())),
            reads: Arc::default(),
            look,
            looked,
            start: Mutex::new(Some((asked_to_look, report))),
            started: Mutex::new(0),
        }
    }

    fn connect(&self, user: u32) -> Connected {
        let wanted = Wanted { server: "echo".to_owned(), programs: PathBuf::from("programs"), service: None };

        folder::connect(self.folder.path(), user, &[wanted], false, || {
            *self.started.lock().unwrap() += 1;
            let (asked_to_look, report) = self.start.lock().unwrap().take().unwrap();
            let root = self.folder.path().to_path_buf();
            let now = Arc::clone(&self.now);
            let echo = Arc::clone(&self.echo);
            let reads = Arc::clone(&self.reads);
            std::thread::spawn(move || {
                let mut first = true;
                let wait = || {
                    if !first {
                        report.send(()).unwrap();
                    }
                    first = false;
                    // A test that ends early leaves the session waiting until the process ends.
                    let _ = asked_to_look.recv();
                };
                let clock = move || {
                    let time = *now.lock().unwrap();
                    reads.fetch_add(1, Ordering::SeqCst);

                    time
                };
                folder::serve(&root, clock, wait, move |_, _, _| Ok(Box::new(Shared(Arc::clone(&echo))))).unwrap();
            });

            Ok(())
        })
        .unwrap()
    }

    /// Moves the clock by `time` and has the session look at it once. False when the session ended.
    fn pass(&self, time: Duration) -> bool {
        *self.now.lock().unwrap() += time;
        self.look.send(()).unwrap();

        self.looked.recv_timeout(STEP).is_ok()
    }

    /// Sends the server at `port` a word, and waits until the session has seen the connection end.
    fn use_server(&self, port: u16) {
        let reads = self.reads.load(Ordering::SeqCst);
        let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        connection.write_all(b"one").unwrap();
        connection.shutdown(std::net::Shutdown::Write).unwrap();
        let mut answer = Vec::new();
        connection.read_to_end(&mut answer).unwrap();
        assert_eq!(answer, b"one");
        // The session counts a connection out on a thread of its own, after the last byte has left it, and reads its
        // clock as it does.
        assert!(poll_until(STEP, || self.reads.load(Ordering::SeqCst) > reads), "the session holds the connection");
    }
}

/// The number of a process that has ended.
fn ended_process() -> u32 {
    let mut ended = process::spawn(&mut Command::new("true")).unwrap();
    ended.wait().unwrap();

    ended.id()
}

#[test]
fn a_folder_has_one_session_which_every_command_reaches() {
    let serving = Serving::new();

    let first = serving.connect(std::process::id());
    let second = serving.connect(std::process::id());

    assert_eq!(*serving.started.lock().unwrap(), 1);
    assert_eq!(first.ports, second.ports);
    assert_eq!(first.password, second.password);
    serving.use_server(first.ports[0]);
}

#[test]
fn the_session_keeps_its_files_to_itself() {
    let serving = Serving::new();

    let connected = serving.connect(std::process::id());

    let data = serving.folder.path().join(".data");
    assert_eq!(fs::read_to_string(data.join(".gitignore")).unwrap(), "*\n");
    assert_eq!(fs::read_to_string(data.join("password")).unwrap(), connected.password);
    assert_eq!(fs::metadata(data.join("password")).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(connected.password.len(), 32);
}

#[test]
fn a_second_session_of_a_folder_returns_at_once() {
    let serving = Serving::new();
    serving.connect(std::process::id());

    folder::serve(serving.folder.path(), Instant::now, || panic!("a second session ran"), folder::backend).unwrap();
}

#[test]
fn a_session_stays_while_the_process_that_asked_lives() {
    let serving = Serving::new();
    let port = serving.connect(std::process::id()).ports[0];
    serving.use_server(port);

    assert!(serving.pass(MINUTE * 120));

    serving.use_server(port);
}

#[test]
fn a_server_stops_after_15_minutes_and_the_session_ends_30_minutes_later() {
    let serving = Serving::new();
    let port = serving.connect(ended_process()).ports[0];
    serving.use_server(port);

    assert!(serving.pass(MINUTE * 14));
    let before = serving.echo.stops.load(Ordering::SeqCst);
    assert!(serving.pass(MINUTE));
    let after = serving.echo.stops.load(Ordering::SeqCst);

    assert!(serving.pass(MINUTE * 29));
    assert!(!serving.pass(MINUTE));
    assert_eq!((before, after), (0, 1));
    assert!(!serving.folder.path().join(".data/session.json").exists());
}

#[test]
fn a_session_whose_folder_is_deleted_stops_its_servers_and_ends() {
    let serving = Serving::new();
    let port = serving.connect(std::process::id()).ports[0];
    serving.use_server(port);

    fs::remove_dir_all(serving.folder.path().join(".data")).unwrap();

    assert!(!serving.pass(Duration::from_secs(1)));
    assert_eq!(serving.echo.stops.load(Ordering::SeqCst), 1);
}

#[test]
fn a_command_starts_a_session_in_place_of_a_killed_one() {
    let serving = Serving::new();
    // What a killed session leaves: where it listened, and nothing there.
    let data = serving.folder.path().join(".data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("password"), "old").unwrap();
    fs::write(data.join("session.json"), r#"{"port":1}"#).unwrap();

    let connected = serving.connect(std::process::id());

    assert_eq!(*serving.started.lock().unwrap(), 1);
    assert_eq!(connected.password, "old");
}

/// A server that records which folder's it was taken over and ended for.
struct Orphan {
    folder: std::path::PathBuf,
    ended: std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>,
}

impl mago_session::Server for Orphan {
    fn start(&self) -> std::io::Result<std::net::SocketAddr> {
        Err(std::io::Error::other("nothing is started for a folder whose session is gone"))
    }

    fn stop(&self) {
        self.ended.lock().unwrap().push(self.folder.clone());
    }
}

#[test]
fn the_servers_of_a_session_that_is_gone_are_ended_and_those_of_a_live_one_stay() {
    let registry = tempfile::tempdir().unwrap();
    let (gone, live) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let wanted = [Wanted { server: "redis".to_owned(), programs: registry.path().to_path_buf(), service: None }];
    for root in [gone.path(), live.path()] {
        folder::prepare(root).unwrap();
        folder::remember(registry.path(), root, &wanted).unwrap();
    }
    for file in [".data/session.lock", ".data/password"] {
        std::fs::write(gone.path().join(file), "left").unwrap();
    }
    let held = std::fs::File::create(live.path().join(".data/session.lock")).unwrap();
    held.lock().unwrap();
    let ended = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let backend = |_: &Wanted, data: &std::path::Path, _: &str| {
        Ok(Box::new(Orphan { folder: data.to_path_buf(), ended: std::sync::Arc::clone(&ended) })
            as Box<dyn mago_session::Server>)
    };

    folder::end_orphans(registry.path(), backend);
    folder::end_orphans(registry.path(), backend);

    assert_eq!(*ended.lock().unwrap(), [gone.path().join(".data")]);
    assert_eq!(std::fs::read_dir(registry.path()).unwrap().count(), 1, "the live folder stays listed");
}

/// A deletion of many worktrees ends one session while the next folder is half gone, and that session looks at the
/// others: a file it made there would stop the deletion.
#[test]
fn a_folder_that_is_being_deleted_gets_no_new_file_from_another_sessions_end() {
    let registry = tempfile::tempdir().unwrap();
    let wanted = [Wanted { server: "redis".to_owned(), programs: registry.path().to_path_buf(), service: None }];
    let lock_gone = tempfile::tempdir().unwrap();
    let password_gone = tempfile::tempdir().unwrap();
    for root in [lock_gone.path(), password_gone.path()] {
        folder::prepare(root).unwrap();
        folder::remember(registry.path(), root, &wanted).unwrap();
    }
    std::fs::write(password_gone.path().join(".data/session.lock"), "").unwrap();

    folder::end_orphans(registry.path(), |_: &Wanted, _: &std::path::Path, _: &str| {
        Err(std::io::Error::other("no server is looked for in a folder that is being deleted"))
    });

    for (root, files) in [(lock_gone.path(), 1), (password_gone.path(), 2)] {
        assert_eq!(std::fs::read_dir(root.join(".data")).unwrap().count(), files, "{}", root.display());
    }
}
