//! One service of a project's `sharp.toml`, run as a group of processes of its own, with its files in `.data/`.

use std::fs;
use std::fs::File;
use std::io;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpStream;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::thread;
use std::time::Duration;

use mago_database::clock::poll_until;
use mago_database::process;
use serde::Deserialize;
use serde::Serialize;

use crate::Server;

/// How long a service has to listen after its start, past what a Java server takes on a busy computer.
const START: Duration = Duration::from_mins(2);

/// How long a service has to end after it was asked to, before it is killed.
const STOP: Duration = Duration::from_secs(30);

/// How a service is started, as the last command that needs it wrote it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Definition {
    /// The program that runs a command line, then its arguments, before the line.
    pub shell: Vec<String>,
    /// The command line that listens.
    pub line: String,
    /// The folder it runs in.
    pub folder: PathBuf,
    /// The variables it gets besides those of the session.
    pub environment: Vec<(String, String)>,
    /// The port of this computer it listens on.
    pub port: u16,
}

impl Definition {
    /// Writes it as the one the service in the folder `service` starts from, which only its owner can read, since its
    /// variables hold keys.
    ///
    /// # Errors
    ///
    /// When it can't be written.
    pub fn write(&self, service: &Path) -> io::Result<()> {
        fs::create_dir_all(service)?;
        let unfinished = service.join("service.json.unfinished");
        let mut options = File::options();
        options.create(true).truncate(true).write(true).mode(0o600);
        serde_json::to_writer(options.open(&unfinished)?, self)?;

        fs::rename(unfinished, service.join("service.json"))
    }
}

/// The processes of a running service, by which they are ended.
#[derive(Serialize, Deserialize)]
struct Running {
    group: i32,
    port: u16,
}

/// A service, whose definition and record are in one folder.
pub struct Service {
    folder: PathBuf,
    /// The processes this one started or took over, which are ended also when the folder and its record are gone.
    held: Mutex<Option<Running>>,
}

impl Service {
    /// The service whose files are in the folder `folder`.
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, held: Mutex::new(None) }
    }

    fn hold(&self, running: Running) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(running);
    }

    fn running(&self) -> Option<Running> {
        serde_json::from_slice(&fs::read(self.folder.join("running.json")).ok()?).ok()
    }

    fn spawn(&self, definition: &Definition) -> io::Result<Child> {
        let Some((program, arguments)) = definition.shell.split_first() else {
            return Err(io::Error::other("A service needs a shell."));
        };
        let log = File::options().create(true).append(true).open(self.folder.join("log"))?;
        let mut command = Command::new(program);
        command
            .args(arguments)
            .arg(&definition.line)
            .current_dir(&definition.folder)
            .envs(definition.environment.iter().map(|(name, value)| (name, value)))
            // A group of its own, so that one signal ends the shell and all it started.
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));

        process::spawn(&mut command)
    }
}

impl Server for Service {
    fn start(&self) -> io::Result<SocketAddr> {
        let definition: Definition = serde_json::from_slice(&fs::read(self.folder.join("service.json"))?)?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, definition.port));
        // One an earlier session left running is taken over.
        if let Some(running) = self.running().filter(|running| running.port == definition.port)
            && answers(address)
        {
            self.hold(running);

            return Ok(address);
        }
        self.stop();
        let mut child = self.spawn(&definition)?;
        let group = i32::try_from(child.id()).map_err(io::Error::other)?;
        let record = Running { group, port: definition.port };
        fs::write(self.folder.join("running.json"), serde_json::to_vec(&record)?)?;
        self.hold(record);
        let mut ended = false;
        let ready = poll_until(START, || {
            ended = !matches!(child.try_wait(), Ok(None));
            ended || answers(address)
        });
        // Its exit is read when it comes, so that no dead process stays.
        thread::Builder::new().name("sharp-session-service".to_owned()).spawn(move || child.wait())?;
        if ready && !ended {
            return Ok(address);
        }
        end(group);
        let how = if ended {
            "ended before it listened".to_owned()
        } else {
            format!("didn't listen within {} seconds", START.as_secs())
        };

        Err(io::Error::other(format!("A service {how}: see {}.", self.folder.join("log").display())))
    }

    fn stop(&self) {
        // Only a port that answers proves the recorded group is still the service's, and not one that took its number
        // after a restart of the computer.
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(running) = held.or_else(|| self.running())
            && answers(SocketAddr::from((Ipv4Addr::LOCALHOST, running.port)))
        {
            end(running.group);
        }
        // A record that is left over is replaced by the next start.
        let _ = fs::remove_file(self.folder.join("running.json"));
    }
}

fn answers(address: SocketAddr) -> bool {
    TcpStream::connect(address).is_ok()
}

/// Ends every process of the group `group`, by asking first.
fn end(group: i32) {
    if signal(group, libc::SIGTERM) && !poll_until(STOP, || !signal(group, 0)) {
        signal(group, libc::SIGKILL);
    }
}

/// Sends `number` to the group, and says whether it still has a process.
fn signal(group: i32, number: libc::c_int) -> bool {
    if group <= 1 {
        return false;
    }
    // SAFETY: a negative number names a process group, and the group is one `sharp` started.
    let sent = unsafe { libc::kill(-group, number) };

    sent == 0
}
