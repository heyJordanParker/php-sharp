//! `sharp watch` follows `dotnet watch`: it builds and starts the app as `sharp run` does, and on each change to what
//! the build read, or under `public/`, it builds again, stops the app and starts it again.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;

use mago_extension_api::ForegroundProcess;

#[cfg(feature = "native")]
use crate::commands::browser;
use crate::commands::changes::Changes;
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

/// What the build reads of the project beside its sources: what the app serves, its stylesheet, and the folders of its
/// own components in React, Svelte or Vue.
fn served(root: &Path) -> Vec<String> {
    let settings = mago_database::workspace::settings(root).ok().flatten();
    let own = settings.into_iter().flat_map(|settings| settings.npm_folders);

    ["public".to_owned(), "app/Web.css".to_owned()].into_iter().chain(own).collect()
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
            .chain([OsString::from("build")])
            .collect();
        let mut changes = Changes::of(&configuration, |_| {}, build, &served(&root))?;
        let mut running: Option<ForegroundProcess> = None;
        #[cfg(feature = "native")]
        let mut builds = 0_u32;
        loop {
            if changes.build()? {
                // Dropping the last app stops it, so the next one can listen where it did.
                drop(running.take());
                running = match ForegroundProcess::spawn(&mut app.command()) {
                    Ok(app) => {
                        #[cfg(feature = "native")]
                        {
                            builds += 1;
                            browser::mark_build(&root, builds);
                        }

                        Some(app)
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
