use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::commands::packages;

/// Adds something to the project: `sharp add package <name>`, or `sharp add npm:<name>`.
#[derive(Parser, Debug)]
#[command(
    name = "add",
    about = "Add a package to the project",
    args_conflicts_with_subcommands = true,
    arg_required_else_help = true
)]
pub struct AddCommand {
    #[command(subcommand)]
    pub command: Option<AddSubcommand>,

    /// A package from npm, as `npm:<name>` or `npm:<name>@<version>`.
    #[arg(value_parser = from_npm)]
    pub npm: Option<NpmPackage>,

    /// The feature that needs it, rather than every install.
    #[arg(long)]
    pub feature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmPackage {
    pub name: String,
    pub range: Option<String>,
}

fn from_npm(written: &str) -> Result<NpmPackage, String> {
    let spec = written.strip_prefix("npm:").filter(|spec| !spec.is_empty());
    let spec = spec.ok_or_else(|| "a package from npm is written `npm:<name>`".to_owned())?;
    // A scoped name starts with an `@` of its own.
    let at = spec.char_indices().skip(1).find(|(_, character)| *character == '@').map(|(at, _)| at);
    let (name, range) = match at {
        Some(at) => (&spec[..at], Some(spec[at + 1..].to_owned())),
        None => (spec, None),
    };

    Ok(NpmPackage { name: name.to_owned(), range })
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
        let Some(AddSubcommand::Package(package)) = &self.command else {
            return packages::exit(match &self.npm {
                Some(NpmPackage { name, range }) => {
                    packages::add_npm(workspace, name, range.as_deref(), self.feature.as_deref())
                }
                None => Err("`sharp add` takes a package, as `sharp add npm:<name>`.".to_owned()),
            });
        };
        let (name, range) = match package.name.split_once(':') {
            Some((name, range)) => (name, Some(range)),
            None => (package.name.as_str(), None),
        };

        packages::run(workspace, &["require", &package.name], || {
            packages::add(workspace, name, range, package.feature.as_deref(), package.platform.as_deref())
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_package_from_npm_is_added_by_its_prefix() {
        let added = |line: &[&str]| AddCommand::try_parse_from(line).unwrap().npm.unwrap();

        let scoped = added(&["add", "npm:@stripe/stripe-js@^10"]);

        assert_eq!(scoped, NpmPackage { name: "@stripe/stripe-js".to_owned(), range: Some("^10".to_owned()) });
        assert_eq!(added(&["add", "npm:zod"]), NpmPackage { name: "zod".to_owned(), range: None });
        assert!(AddCommand::try_parse_from(["add", "zod"]).is_err());
        assert!(AddCommand::try_parse_from(["add", "package", "psr/log"]).unwrap().command.is_some());
    }
}
