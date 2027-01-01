//! `sharp watch` follows `dotnet watch`: it builds and starts the app as `sharp run` does, and on each change to what
//! the build read, or under `public/`, it builds again, stops the app and starts it again. The open pages of an app that
//! has pages in the browser then load again.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::Parser;

use mago_extension_api::ForegroundProcess;

use crate::commands::changes::Changes;
#[cfg(feature = "native")]
use crate::commands::native;
#[cfg(feature = "native")]
use crate::commands::reload;
#[cfg(feature = "native")]
use crate::commands::reload::Reload;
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
        // `sharp build` with the options given before `watch`.
        let build = std::env::args_os()
            .skip(1)
            .take_while(|argument| argument != "watch")
            .chain(["build", "--quick"].map(OsString::from))
            .collect();
        let mut changes = Changes::of(&configuration, |_| {}, build, &["public"])?;
        let mut running: Option<ForegroundProcess> = None;
        #[cfg(feature = "native")]
        let reload = match native::has_pages(&root).then(Reload::start).transpose() {
            Ok(reload) => reload,
            Err(error) => {
                eprintln!("error: sharp can't tell the pages of a new build: {error}.");

                return Ok(ExitCode::FAILURE);
            }
        };
        loop {
            if changes.build()? {
                // Dropping the last app stops it, so the next one can listen where it did.
                drop(running.take());
                let mut command = app.command();
                #[cfg(feature = "native")]
                command.envs(reload.iter().map(|reload| (reload::VARIABLE, reload.address())));
                running = match ForegroundProcess::spawn(&mut command) {
                    Ok(app) => Some(app),
                    Err(error) => {
                        eprintln!("error: sharp can't start the app: {error}.");

                        return Ok(ExitCode::FAILURE);
                    }
                };
                #[cfg(feature = "native")]
                reload.iter().for_each(Reload::tell);
            } else {
                eprintln!("error: the build failed. The app keeps running until the next save.");
            }
            changes.follow_the_last_build();
            let changed = changes.wait()?;
            tracing::info!("{} changed.", changed.display());
        }
    }
}
