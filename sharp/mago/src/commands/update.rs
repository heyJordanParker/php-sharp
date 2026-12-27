use std::path::Path;
use std::process::ExitCode;

use clap::Parser;

use crate::commands::packages;
use crate::commands::supply;

/// Locks the newest versions the project takes, and installs them.
#[derive(Parser, Debug)]
#[command(name = "update", about = "Update the project's packages")]
pub struct UpdateCommand {
    /// The one package to update, as `vendor/name`.
    pub name: Option<String>,
}

impl UpdateCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let arguments: Vec<&str> = std::iter::once("update").chain(self.name.as_deref()).collect();

        let updated = packages::run(workspace, &arguments, || packages::update(workspace, self.name.as_deref()));
        if updated != ExitCode::SUCCESS || self.name.is_some() {
            return updated;
        }
        // Each server moves to the newest version of the major one it is at.
        match supply::update_servers(workspace, false) {
            Ok(moved) => {
                for server in moved {
                    if server.from != server.to {
                        println!("Moved {} from {} to {}.", server.server, server.from, server.to);
                    }
                    if let Some(newer) = server.newer {
                        println!("{} {newer} is out. Run `sharp database upgrade`.", server.server);
                    }
                }

                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("error: {message}");

                ExitCode::FAILURE
            }
        }
    }
}
