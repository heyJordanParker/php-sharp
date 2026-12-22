use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::commands::packages;

/// Lists something of the project: `sharp list package`.
#[derive(Parser, Debug)]
#[command(name = "list", about = "List the project's packages")]
pub struct ListCommand {
    #[command(subcommand)]
    pub command: ListSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum ListSubcommand {
    /// List the installed packages.
    ///
    /// **Usage**: `sharp list package [--outdated|--vulnerable]`
    #[command(name = "package")]
    Package(ListPackageCommand),
}

#[derive(Parser, Debug)]
pub struct ListPackageCommand {
    /// Only those behind the newest version.
    #[arg(long, conflicts_with = "vulnerable")]
    pub outdated: bool,

    /// Only those with a known vulnerability.
    #[arg(long)]
    pub vulnerable: bool,
}

impl ListCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let ListSubcommand::Package(package) = &self.command;
        let composers: &[&str] = match (package.outdated, package.vulnerable) {
            (true, _) => &["outdated"],
            (_, true) => &["audit"],
            _ => &["show"],
        };

        packages::run(workspace, composers, || packages::list(workspace, package.outdated, package.vulnerable))
    }
}
