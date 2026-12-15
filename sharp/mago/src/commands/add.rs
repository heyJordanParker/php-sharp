use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::commands::restore::Install;

/// Adds something to the project: `sharp add package <name>`.
#[derive(Parser, Debug)]
#[command(name = "add", about = "Add a package to the project")]
pub struct AddCommand {
    #[command(subcommand)]
    pub command: AddSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum AddSubcommand {
    /// Require a package and install it, as Composer's `require` does, with the Composer and the engine the install holds.
    ///
    /// **Usage**: `sharp add package <name>`
    #[command(name = "package")]
    Package(AddPackageCommand),
}

#[derive(Parser, Debug)]
pub struct AddPackageCommand {
    /// The package, as `vendor/name` or `vendor/name:constraint`.
    pub name: String,
}

impl AddCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let AddSubcommand::Package(package) = &self.command;
        match Install::find() {
            Ok(install) => install.composer(workspace, &["require", &package.name]),
            Err(message) => {
                eprintln!("{message}");

                ExitCode::FAILURE
            }
        }
    }
}
