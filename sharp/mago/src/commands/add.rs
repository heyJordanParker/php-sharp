use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;

#[cfg(feature = "native")]
use crate::commands::components;
use crate::commands::packages;

/// Adds something to the project: `sharp add package <name>` or `sharp add npm:<name>`.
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

    /// Write shadcn's components into the app in PHP#, with the ones they show.
    ///
    /// **Usage**: `sharp add component <name>...`
    #[cfg(feature = "native")]
    #[command(name = "component")]
    Component {
        /// The components, as `dialog`. Without one, `sharp` lists them.
        names: Vec<String>,
    },

    /// Write an icon of Lucide into the app as a component.
    ///
    /// **Usage**: `sharp add icon <name>...`
    #[cfg(feature = "native")]
    #[command(name = "icon")]
    Icon {
        /// The icons, as https://lucide.dev names them, such as `trash-2`.
        #[arg(required = true)]
        names: Vec<String>,
    },

    /// Add a package from npm, as `sharp add npm:zod` or `sharp add npm:zod@^3`.
    #[command(external_subcommand)]
    Npm(Vec<String>),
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
        let package = match &self.command {
            AddSubcommand::Package(package) => package,
            #[cfg(feature = "native")]
            AddSubcommand::Component { names } => return packages::exit(components::add(workspace, names)),
            #[cfg(feature = "native")]
            AddSubcommand::Icon { names } => return packages::exit(components::add_icons(workspace, names)),
            AddSubcommand::Npm(named) => return packages::exit(packages::add_from_npm(workspace, named)),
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
