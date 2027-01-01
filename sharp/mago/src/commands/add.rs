use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

use crate::commands::packages;
use crate::commands::packages::NpmAsked;
use crate::commands::shadcn;

/// Adds something to the project: `sharp add package <name>`, `sharp add npm:<name>`, or `sharp add shadcn:<name>`.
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

    /// Packages from npm, each as `npm:<name>` or `npm:<name>@<version>`, and components of shadcn's, each as
    /// `shadcn:<name>`, whose files it writes into `app/Components/Ui/`.
    #[arg(value_parser = from_registry)]
    pub names: Vec<Named>,

    /// The feature that needs it, rather than every install.
    #[arg(long)]
    pub feature: Option<String>,
}

/// What a name with its registry before it adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    Npm(NpmAsked),
    Shadcn(String),
}

fn from_registry(written: &str) -> Result<Named, String> {
    if let Some(name) = written.strip_prefix("shadcn:").filter(|name| !name.is_empty()) {
        return Ok(Named::Shadcn(name.to_owned()));
    }
    let spec = written.strip_prefix("npm:").filter(|spec| !spec.is_empty());
    let spec = spec.ok_or_else(|| {
        "a package from npm is written `npm:<name>`, and a component of shadcn's `shadcn:<name>`".to_owned()
    })?;
    // A scoped name starts with an `@` of its own.
    let at = spec.char_indices().skip(1).find(|(_, character)| *character == '@').map(|(at, _)| at);
    let (name, range) = match at {
        Some(at) => (&spec[..at], Some(spec[at + 1..].to_owned())),
        None => (spec, None),
    };

    Ok(Named::Npm((name.to_owned(), range)))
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
            return packages::exit(self.add(workspace));
        };
        let (name, range) = match package.name.split_once(':') {
            Some((name, range)) => (name, Some(range)),
            None => (package.name.as_str(), None),
        };

        packages::run(workspace, &["require", &package.name], || {
            packages::add(workspace, name, range, package.feature.as_deref(), package.platform.as_deref())
        })
    }

    fn add(&self, workspace: &Path) -> Result<(), String> {
        let mut asked: Vec<NpmAsked> = Vec::new();
        let mut components = Vec::new();
        for name in &self.names {
            match name {
                Named::Npm(package) => asked.push(package.clone()),
                Named::Shadcn(component) => components.push(component.clone()),
            }
        }
        if !components.is_empty() {
            asked.extend(shadcn::write(workspace, components)?);
        }
        if asked.is_empty() {
            return Ok(());
        }

        packages::add_npm(workspace, &asked, self.feature.as_deref())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_package_from_npm_is_added_by_its_prefix() {
        let added = |line: &[&str]| AddCommand::try_parse_from(line).unwrap().names;

        let scoped = added(&["add", "npm:@stripe/stripe-js@^10", "shadcn:dialog"]);

        let stripe = Named::Npm(("@stripe/stripe-js".to_owned(), Some("^10".to_owned())));
        assert_eq!(scoped, [stripe, Named::Shadcn("dialog".to_owned())]);
        assert_eq!(added(&["add", "npm:zod"]), [Named::Npm(("zod".to_owned(), None))]);
        assert!(AddCommand::try_parse_from(["add", "zod"]).is_err());
        assert!(AddCommand::try_parse_from(["add", "package", "psr/log"]).unwrap().command.is_some());
    }
}
