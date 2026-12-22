//! `sharp watch` follows `dotnet watch`: it builds and starts the app as `sharp run` does, and on each change to what
//! the build read, or under `public/`, it builds again, stops the app and starts it again.

use std::process::Child;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

use clap::Parser;

use mago_database::process;

use crate::commands::changes;
use crate::commands::changes::Changes;
use crate::commands::changes::RUNNING;
use crate::commands::run::App;
use crate::config::Configuration;
use crate::error::Error;

/// Runs the project as `sharp run` does, and runs it again after each change.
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
    pub fn execute(self, configuration: Configuration) -> Result<ExitCode, Error> {
        let root = configuration.source.workspace.clone();
        let app = match App::resolve(&root, &self.arguments, self.urls.as_deref(), true) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        let mut changes = Changes::of(&configuration, &["public"])?;
        let mut running: Option<Child> = None;
        loop {
            if changes::build()? {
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
            changes.follow_the_last_build();
            let changed = changes.wait()?;
            tracing::info!("{} changed.", changed.display());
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
