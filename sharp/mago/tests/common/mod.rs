#![allow(dead_code)]

pub mod compiling;

use std::borrow::Cow;
use std::io::BufRead;
use std::io::BufReader;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::time::Duration;

use mago_database::DatabaseConfiguration;
use mago_database::GlobSettings;
use mago_database::process;
use mago_extension::HostFile;
use mago_extension::Hosts;
use mago_extension_api::ExtensionHost;
use mago_extension_api::Value;
use mago_extension_api::WorkerError;
use mago_extension_api::WorkerRequestHandler;

/// The deadline and the backstop of a host whose test checks neither: a day, longer than any CI job runs, so a loaded
/// machine never reaches it, where `Duration::MAX` would overflow the engine's clock.
pub const NO_DEADLINE: Duration = Duration::from_secs(24 * 60 * 60);

/// A `sharp build --watch` that a test reads the log of as the watch writes it, so the test waits for the watch's own
/// events, each wait ending at the watch's deadline. Dropping it stops the watch with SIGTERM, which the watch ends the
/// processes it started on, as a kill would not let it.
pub struct Watch {
    child: Child,
    log: Arc<(Mutex<Log>, Condvar)>,
    deadline: Duration,
}

/// What a watch wrote to its stderr so far, and whether it closed it.
#[derive(Default)]
struct Log {
    text: String,
    closed: bool,
}

impl Watch {
    /// Starts the watch `command` runs, with its stderr read line by line, each of whose waits ends at `deadline`.
    pub fn start(command: &mut Command, deadline: Duration) -> Self {
        let mut child = process::spawn(command.stderr(Stdio::piped())).unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let log = Arc::new((Mutex::new(Log::default()), Condvar::new()));
        let written = Arc::clone(&log);
        std::thread::spawn(move || {
            let (log, wrote) = &*written;
            let mut line = Vec::new();
            while stderr.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                log.lock().unwrap().text.push_str(&String::from_utf8_lossy(&line));
                wrote.notify_all();
                line.clear();
            }
            log.lock().unwrap().closed = true;
            wrote.notify_all();
        });

        Self { child, log, deadline }
    }

    /// Waits until `done` holds of the watch's log, and returns whether it did before the watch closed its stderr and
    /// before its deadline.
    pub fn until(&self, done: impl Fn(&str) -> bool) -> bool {
        let (log, wrote) = &*self.log;
        let (log, _) = wrote
            .wait_timeout_while(log.lock().unwrap(), self.deadline, |log| !log.closed && !done(&log.text))
            .unwrap();

        done(&log.text)
    }

    /// What the watch logged so far.
    pub fn log(&self) -> String {
        self.log.0.lock().unwrap().text.clone()
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Stops the watch and returns what it logged.
    pub fn stop(mut self) -> String {
        self.terminate().unwrap();

        self.log()
    }

    /// Sends the watch SIGTERM, or kills it where there is none, and waits for it.
    fn terminate(&mut self) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            let id = libc::pid_t::try_from(self.child.id()).map_err(std::io::Error::other)?;
            // SAFETY: `kill` only sends a signal, to a child that is not waited for yet, so its id still names it.
            if unsafe { libc::kill(id, libc::SIGTERM) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        #[cfg(not(unix))]
        self.child.kill()?;

        self.child.wait().map(drop)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if self.child.try_wait().is_ok_and(|status| status.is_none()) {
            self.terminate().ok();
        }
    }
}

/// Makes `path` a program that runs `steps` with `sh`: a link to the one checked-in script, which reads them from
/// `<path>.steps`. macOS checks each new executable file the first time it starts, one at a time for the whole machine,
/// so a test that wrote its own would wait behind every other program a busy machine starts.
#[cfg(unix)]
pub fn script(path: &Path, steps: &str) {
    let mut read = path.as_os_str().to_owned();
    read.push(".steps");
    std::fs::write(read, steps).unwrap();
    std::os::unix::fs::symlink(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/script"), path).unwrap();
}

/// Fails the test unless the PHP SDK's Composer dependencies are installed, which `sharp/bin/build-mago` installs.
pub fn require_php_sdk(repository: &std::path::Path) {
    assert!(
        repository.join("vendor/autoload.php").is_file(),
        "The PHP SDK isn't installed: run `composer install` in sharp/mago."
    );
}

/// The extension host `acme` whose worker `file` registers, as mago runs it from the repository: in each thread's
/// interpreter of the engine linked into the test binary, with its `deadline` of CPU time, its `backstop` of wall time,
/// and `environment`.
pub fn host(
    file: &Path,
    deadline: Duration,
    backstop: Duration,
    environment: &[(&str, &str)],
) -> Box<dyn ExtensionHost> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = HostFile {
        name: "acme".to_owned(),
        file: file.to_path_buf(),
        deadline,
        backstop,
        environment: environment.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
        ini: built_code(),
    };
    let sdk = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sdk");
    let library = built_folder("library").join("autoload.php");

    Box::new(
        Hosts::new(vec![file], repository.to_path_buf(), &sdk, Some(library), None)
            .expect("the extension host starts")
            .hosts()
            .remove(0),
    )
}

/// The PHP settings that point a test's engine at the library's and the analysis SDK's code, which
/// `sharp/bin/build-mago` writes beside mago, one folder above the test binaries in `deps`.
pub fn built_code() -> std::collections::BTreeMap<String, String> {
    [("sharp.library_code", "library-code"), ("sharp.analysis_code", "analysis-code")]
        .into_iter()
        .map(|(setting, folder)| (setting.to_owned(), built_folder(folder).to_string_lossy().into_owned()))
        .collect()
}

/// The folder `sharp/bin/build-mago` writes beside mago, one folder above the test binaries in `deps`.
fn built_folder(name: &str) -> PathBuf {
    let executable = std::env::current_exe().expect("the test binary has a path");
    let profile = executable.parent().and_then(Path::parent).expect("the test binary is in the profile's deps");

    profile.join(name)
}

pub fn database_configuration(
    workspace: impl Into<PathBuf>,
    paths: Vec<Cow<'static, [u8]>>,
) -> DatabaseConfiguration<'static> {
    DatabaseConfiguration {
        workspace: Cow::Owned(workspace.into()),
        paths,
        includes: Vec::new(),
        patches: Vec::new(),
        excludes: Vec::new(),
        extensions: vec![Cow::Borrowed(b"php")],
        glob: GlobSettings::default(),
    }
}

/// What a malformed worker answers: its own `response` changed, after the codebase queries it asks through `handler`.
pub type Corruption = fn(Vec<Value>, &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError>;

/// The host `host` whose worker answers each request as `corruption` changes its answer, as a worker whose message
/// mago can't read does.
#[derive(Debug)]
pub struct Corrupted {
    pub host: Box<dyn ExtensionHost>,
    pub corruption: Corruption,
}

impl ExtensionHost for Corrupted {
    fn broadcast(&self, request: &[Value]) -> Result<Vec<Value>, WorkerError> {
        self.host.broadcast(request)
    }

    fn broadcast_sequence(&self, group: Option<u64>, requests: &[Vec<Value>]) -> Result<Vec<Vec<Value>>, WorkerError> {
        self.host.broadcast_sequence(group, requests)
    }

    fn request(
        &self,
        request: Vec<Value>,
        running: Option<&dyn std::fmt::Display>,
        handler: &mut dyn WorkerRequestHandler,
    ) -> Result<Vec<Value>, WorkerError> {
        let response = self.host.request(request, running, handler)?;

        (self.corruption)(response, handler)
    }

    fn enable_worker_reduction(&self) {
        self.host.enable_worker_reduction();
    }

    fn reduce(&self) -> Result<Vec<Value>, WorkerError> {
        self.host.reduce()
    }
}
