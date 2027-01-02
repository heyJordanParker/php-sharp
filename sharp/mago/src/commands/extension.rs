//! Inspect the configured extensions, of which a project has none.

use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::config::Configuration;
use crate::error::Error;

/// Manage external extensions configured for this workspace.
#[derive(Parser, Debug)]
#[command(name = "extension", about = "Inspect and validate external extensions.")]
pub struct ExtensionCommand {
    #[command(subcommand)]
    command: ExtensionSubcommand,
}

#[derive(Subcommand, Debug)]
enum ExtensionSubcommand {
    /// List configured extensions and the linter rules they expose.
    List {
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Validate every configured extension.
    Validate,
}

impl ExtensionCommand {
    pub fn execute(self, _configuration: Configuration) -> Result<ExitCode, Error> {
        match self.command {
            ExtensionSubcommand::List { json: true } => {
                let none = serde_json::json!({ "hosts": [], "extensions": [] });
                println!("{}", serde_json::to_string_pretty(&none)?);
            }
            ExtensionSubcommand::List { json: false } | ExtensionSubcommand::Validate => {
                println!("No external extensions are configured.");
            }
        }

        Ok(ExitCode::SUCCESS)
    }
}
