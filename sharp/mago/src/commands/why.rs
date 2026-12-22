use std::path::Path;
use std::process::ExitCode;

use clap::Parser;

use crate::commands::packages;

/// Says why a package is installed.
#[derive(Parser, Debug)]
#[command(name = "why", about = "Say why a package is installed")]
pub struct WhyCommand {
    /// The package, as `vendor/name`.
    pub name: String,
}

impl WhyCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        packages::run(workspace, &["why", &self.name], || packages::why_installed(workspace, &self.name))
    }
}
