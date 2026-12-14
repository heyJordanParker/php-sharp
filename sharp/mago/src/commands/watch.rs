//! `sharp watch` follows `dotnet watch`: it builds and starts the app as `sharp run` does, and on each change under
//! `app/` or `public/` it builds again, stops the app and starts it again.

use std::process::Child;
use std::process::ExitCode;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use clap::ColorChoice;
use clap::Parser;
use notify::RecursiveMode;
use notify::Watcher;

use mago_database::process;

use crate::commands::build::BuildCommand;
use crate::commands::run::App;
use crate::config::Configuration;
use crate::error::Error;

/// The pause after a change in which further changes of the same save join it.
const SETTLE: Duration = Duration::from_millis(30);

/// The process id of the app `sharp watch` runs, which a signal that ends `sharp watch` ends too, or 0.
static RUNNING: AtomicI32 = AtomicI32::new(0);

/// Ends the app and `sharp watch` itself on SIGTERM or SIGINT, since a signal sent to `sharp watch` alone, as a stop
/// sends it, would leave the app running.
extern "C" fn end(_signal: libc::c_int) {
    let app = RUNNING.load(Ordering::SeqCst);
    // SAFETY: `kill` and `_exit` are async-signal-safe.
    unsafe {
        if app > 0 {
            libc::kill(app, libc::SIGTERM);
        }
        libc::_exit(0);
    }
}

/// Runs the project as `sharp run` does, and runs it again after each change under `app/` or `public/`.
#[derive(Parser, Debug)]
#[command(name = "watch", about = "Run the project and restart it when a file changes")]
pub struct WatchCommand {
    /// The URL a web app listens on, as `http://127.0.0.1:8080`.
    #[arg(long, value_name = "URL")]
    pub urls: Option<String>,

    /// A program file of the project, then the arguments the program gets. With none, the project's `app/Web.sharp`, or
    /// else its `app/Commands.sharp`.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, value_name = "FILE")]
    pub arguments: Vec<String>,
}

impl WatchCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let root = configuration.source.workspace.clone();
        let app = match App::resolve(&root, &self.arguments, self.urls.as_deref(), true) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        let (sender, changes) = mpsc::channel();
        let mut watcher = match notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.is_ok_and(|event| !event.kind.is_access()) {
                let _ = sender.send(());
            }
        }) {
            Ok(watcher) => watcher,
            Err(error) => {
                eprintln!("error: sharp can't watch the project: {error}.");

                return Ok(ExitCode::FAILURE);
            }
        };
        for folder in ["app", "public"] {
            let path = root.join(folder);
            if path.is_dir()
                && let Err(error) = watcher.watch(&path, RecursiveMode::Recursive)
            {
                eprintln!("error: sharp can't watch {}: {error}.", path.display());

                return Ok(ExitCode::FAILURE);
            }
        }

        for signal in [libc::SIGTERM, libc::SIGINT] {
            // SAFETY: `end` only calls async-signal-safe functions.
            unsafe { libc::signal(signal, end as extern "C" fn(libc::c_int) as libc::sighandler_t) };
        }
        let mut running: Option<Child> = None;
        loop {
            let built = BuildCommand::default().execute(configuration.clone(), color_choice)?;
            if built.exit_code == ExitCode::SUCCESS {
                stop(&mut running);
                running = match process::spawn(&mut app.command()) {
                    Ok(child) => {
                        RUNNING.store(i32::try_from(child.id()).unwrap_or(0), Ordering::SeqCst);

                        Some(child)
                    }
                    Err(error) => {
                        eprintln!("error: sharp can't start the app: {error}.");

                        return Ok(ExitCode::FAILURE);
                    }
                };
            } else {
                eprintln!("error: the build failed. The app keeps running until the next save.");
            }
            if changes.recv().is_err() {
                stop(&mut running);

                return Ok(ExitCode::SUCCESS);
            }
            while changes.recv_timeout(SETTLE).is_ok() {}
        }
    }
}

/// Stops the app `running` holds, if any.
fn stop(running: &mut Option<Child>) {
    if let Some(mut child) = running.take() {
        RUNNING.store(0, Ordering::SeqCst);
        let _ = child.kill();
        let _ = child.wait();
    }
}
