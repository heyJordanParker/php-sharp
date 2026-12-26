use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::commands::packages;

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

    /// The feature that needs it, rather than every install.
    #[arg(long)]
    pub feature: Option<String>,

    /// The one platform that takes it, as `linux-64`, rather than every platform.
    #[arg(long)]
    pub platform: Option<String>,
}

impl AddCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let AddSubcommand::Package(package) = &self.command;
        let (name, range) = match package.name.split_once(':') {
            Some((name, range)) => (name, Some(range)),
            None => (package.name.as_str(), None),
        };

        packages::run(workspace, &["require", &package.name], || {
            packages::add(workspace, name, range, package.feature.as_deref(), package.platform.as_deref())
        })
    }
}
