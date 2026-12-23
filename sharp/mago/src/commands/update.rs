use std::path::Path;
use std::process::ExitCode;

use clap::Parser;

use crate::commands::packages;

/// Locks the newest versions the project takes, and installs them.
#[derive(Parser, Debug)]
#[command(name = "update", about = "Update the project's packages")]
pub struct UpdateCommand {
    /// The one package to update, as `vendor/name`.
    pub name: Option<String>,
}

impl UpdateCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        packages::run(workspace, || packages::update(workspace, self.name.as_deref()))
    }
}
