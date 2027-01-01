use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::commands::packages;

/// Removes something from the project: `sharp remove package <name>` or `sharp remove npm:<name>`.
#[derive(Parser, Debug)]
#[command(name = "remove", about = "Remove a package from the project")]
pub struct RemoveCommand {
    #[command(subcommand)]
    pub command: RemoveSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum RemoveSubcommand {
    /// Take a package out of the project.
    ///
    /// **Usage**: `sharp remove package <name>`
    #[command(name = "package")]
    Package(RemovePackageCommand),

    /// Take a package from npm out of the project, as `sharp remove npm:zod`.
    #[command(external_subcommand)]
    Npm(Vec<String>),
}

#[derive(Parser, Debug)]
pub struct RemovePackageCommand {
    /// The package, as `vendor/name`.
    pub name: String,

    /// The feature that lists it.
    #[arg(long)]
    pub feature: Option<String>,

    /// The platform whose table lists it.
    #[arg(long)]
    pub platform: Option<String>,
}

impl RemoveCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let package = match &self.command {
            RemoveSubcommand::Package(package) => package,
            RemoveSubcommand::Npm(named) => return packages::exit(packages::remove_from_npm(workspace, named)),
        };

        packages::run(workspace, &["remove", &package.name], || {
            packages::remove(workspace, &package.name, package.feature.as_deref(), package.platform.as_deref())
        })
    }
}
