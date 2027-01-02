//! `sharp watch` follows `dotnet watch`: it builds and starts the app as `sharp run` does, and on each change to what
//! the build read, or under `public/`, it builds again, stops the app and starts it again.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_database::project;
use mago_extension_api::ForegroundProcess;

use crate::commands::changes::Changes;
use crate::commands::run::App;
use crate::config::Configuration;
use crate::error::Error;

/// Runs the project as `sharp run` does, and runs it again after each change.
#[derive(Parser, Debug)]
#[command(name = "watch", about = "Run the project and restart it when a file changes")]
pub struct WatchCommand {
    /// The URL a web app listens on, as `http://127.0.0.1:3000`.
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
        let listen = configuration.server.listen.as_deref();
        let mut app = match App::resolve(&root, &self.arguments, self.urls.as_deref(), listen, true) {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        // `sharp build` with the options given before `watch`.
        let build = std::env::args_os()
            .skip(1)
            .take_while(|argument| argument != "watch")
            .chain([OsString::from("build")])
            .collect();
        let mut changes = Changes::of(&configuration, |_| {}, build, &["public"])?;
        let mut running: Vec<ForegroundProcess> = Vec::new();
        loop {
            if !changes.build()? {
                eprintln!("error: the build failed. The app keeps running until the next save.");
            } else if let Err(message) = changes.writing(project::LOCK, || app.supply_servers()) {
                eprintln!("{message}");
            } else if app.check_settings().is_ok()
                && app.prepare_database(&configuration, ColorChoice::Auto).is_ok()
                && app.run_tasks_before().is_ok()
            {
                match app.commands() {
                    Ok(commands) => {
                        // Dropping the last app stops it, so the next one can listen where it did.
                        running.clear();
                        for mut command in commands {
                            match ForegroundProcess::spawn(&mut command) {
                                Ok(process) => running.push(process),
                                Err(error) => {
                                    eprintln!("error: sharp can't start the app: {error}.");

                                    return Ok(ExitCode::FAILURE);
                                }
                            }
                        }
                    }
                    Err(message) => eprintln!("{message}"),
                }
            }
            changes.follow_the_last_build();
            let changed = changes.wait()?;
            tracing::info!("{} changed.", changed.display());
        }
    }
}
