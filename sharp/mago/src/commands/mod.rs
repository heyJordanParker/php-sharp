//! Command-line interface definitions and argument parsing.
//!
//! The `sharp` command is [`SharpCommand`], over the global options of [`CliArguments`]. Each command's arguments
//! live in its own module, and a verb a later slice builds is a [`NotBuilt`] stub.

use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

use clap::ColorChoice;
use clap::Parser;
use clap::Subcommand;
use clap::builder::Styles;
use clap::builder::styling::AnsiColor;
use clap::builder::styling::Effects;

use mago_php_version::PHPVersion;

use crate::commands::build::BuildCommand;
use crate::commands::convert::ConvertCommand;
use crate::commands::cst::CstCommand;
use crate::commands::effects::EffectsCommand;
use crate::commands::extension::ExtensionCommand;
use crate::commands::format::FormatCommand;
use crate::commands::generate_completions::GenerateCompletionsCommand;
use crate::commands::generate_key::GenerateKeyCommand;
use crate::commands::init::InitCommand;
use crate::commands::list_files::ListFilesCommand;
use crate::commands::machine::MachineCommand;
use crate::commands::r#move::MoveCommand;
use crate::commands::outline::OutlineCommand;
use crate::commands::publish::PublishCommand;
use crate::commands::stub::NotBuilt;
use crate::error::Error;

mod args;

pub mod analyze;
pub mod build;
pub mod compile;
pub mod convert;
pub mod cst;
pub mod effects;
pub mod extension;
pub mod fix;
pub mod format;
pub mod generate_completions;
pub mod generate_key;
pub mod guard;
pub mod init;
pub mod lint;
pub mod list_files;
pub mod machine;
pub mod r#move;
mod outcome;
pub mod outline;
pub mod publish;
pub mod stdin_input;
pub mod stub;

/// ANSI color styling configuration for Mago's CLI output.
///
/// This constant defines the color scheme used by [`clap`] when rendering help messages,
/// error messages, and other CLI output. The styling enhances readability and provides
/// visual hierarchy in terminal output.
///
/// # Color Scheme
///
/// - **Headers and Usage**: Bold green
/// - **Literals and Valid Values**: Bold cyan
/// - **Placeholders**: Cyan (non-bold)
/// - **Errors**: Bold red
/// - **Invalid Values**: Bold yellow
///
/// These colors respect terminal color support and will automatically disable if the
/// terminal doesn't support ANSI escape codes.
pub const CLAP_STYLING: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default())
    .error(AnsiColor::Red.on_default().effects(Effects::BOLD))
    .valid(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD));

/// Every `sharp` command.
#[derive(Parser, Debug)]
pub enum SharpCommand {
    /// Check and compile the project.
    ///
    /// Runs the analyzer, the linter and the guard, then compiles every PHP# file into the `.sharp` folder, and stops
    /// at the first one that reports an error.
    ///
    /// **Usage**: `sharp build`
    #[command(name = "build")]
    Build(BuildCommand),

    /// Format the project, then apply the fixes.
    ///
    /// **Usage**: `sharp format [--verify-no-changes]`
    #[command(name = "format")]
    Format(FormatCommand),

    /// Compile the project and keep only what the runtime reads.
    ///
    /// **Usage**: `sharp publish`
    #[command(name = "publish")]
    Publish(PublishCommand),

    /// Convert PHP files into PHP# files.
    ///
    /// **Usage**: `sharp convert`
    #[command(name = "convert")]
    Convert(ConvertCommand),

    /// Move a PHP# class, or every class of a namespace, into another namespace.
    ///
    /// **Usage**: `sharp move`
    #[command(name = "move")]
    Move(MoveCommand),

    /// Inspect what the checker sees: `cst`, `outline`, `machine`, `effects`, `extension` and `list-files`.
    ///
    /// **Usage**: `sharp debug <cst|outline|machine|effects|extension|list-files>`
    #[command(name = "debug")]
    Debug(DebugCommand),

    /// Create a new thing: `sharp new key` prints a key for `SHARP_KEYS`.
    ///
    /// **Usage**: `sharp new <key|web|console>`
    #[command(name = "new")]
    New(NewCommand),

    /// Generate shell completions for the given shell.
    ///
    /// **Usage**: `sharp completions <shell>`
    #[command(name = "completions")]
    Completions(GenerateCompletionsCommand),

    /// Initialize a new configuration file.
    ///
    /// **Usage**: `sharp init`
    #[command(name = "init")]
    Init(InitCommand),

    /// Run the project.
    #[command(name = "run")]
    Run(NotBuilt),

    /// Run the project and restart it when a file changes.
    #[command(name = "watch")]
    Watch(NotBuilt),

    /// Add a migration.
    #[command(name = "migrations")]
    Migrations(NotBuilt),

    /// Update the database.
    #[command(name = "database")]
    Database(NotBuilt),

    /// Run the project's tests.
    #[command(name = "test")]
    Test(NotBuilt),

    /// Install the project's packages.
    #[command(name = "restore")]
    Restore(NotBuilt),

    /// Add a package to the project.
    #[command(name = "add")]
    Add(NotBuilt),
}

/// The checks that show what the checker sees.
#[derive(Parser, Debug)]
pub struct DebugCommand {
    #[command(subcommand)]
    pub command: DebugSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum DebugSubcommand {
    /// Display the concrete syntax tree.
    #[command(name = "cst")]
    Cst(CstCommand),

    /// Print each file's symbols, imports and references.
    #[command(name = "outline")]
    Outline(OutlineCommand),

    /// Print a PHP# machine's graph as a Mermaid state diagram.
    #[command(name = "machine")]
    Machine(MachineCommand),

    /// Check each `extern` line's `uses` against what a test run's calls ran.
    #[command(name = "effects")]
    Effects(EffectsCommand),

    /// Inspect or validate configured external extensions.
    #[command(name = "extension")]
    Extension(ExtensionCommand),

    /// List all files that will be processed.
    #[command(name = "list-files")]
    ListFiles(ListFilesCommand),
}

/// What `sharp new` creates.
#[derive(Parser, Debug)]
pub struct NewCommand {
    #[command(subcommand)]
    pub command: NewSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum NewSubcommand {
    /// Print a new key for the key ring `SHARP_KEYS`, which encrypts each `Secret`'s stored form.
    #[command(name = "key")]
    Key(GenerateKeyCommand),

    /// Create a web project.
    #[command(name = "web")]
    Web(NotBuilt),

    /// Create a console project.
    #[command(name = "console")]
    Console(NotBuilt),
}

/// Top-level CLI arguments parsed by [`clap`].
///
/// This struct contains global options that apply to all Mago commands, plus the
/// specific command to execute. Arguments defined here have the highest precedence
/// in the configuration hierarchy and will override settings from configuration files
/// and environment variables.
///
/// # Configuration Precedence
///
/// Values provided via CLI arguments override all other sources:
///
/// 1. **CLI Arguments** (this struct) - highest precedence
/// 2. **Environment Variables** (`MAGO_*` prefix)
/// 3. **Workspace Config** (`mago.toml`)
/// 4. **Global Config** (`~/.config/mago/config.toml`)
/// 5. **Defaults** - lowest precedence
///
/// # Usage Pattern
///
/// The CLI follows this pattern in [`run()`](crate::run):
///
/// 1. Parse arguments into [`CliArguments`] using [`Parser::parse()`]
/// 2. Initialize logging based on debug mode and color settings
/// 3. Handle `self-update` command specially (no config needed)
/// 4. Load and merge configuration from all sources
/// 5. Validate PHP version if not explicitly allowed
/// 6. Initialize thread pool with configured settings
/// 7. Dispatch to the appropriate command's `execute()` method
///
/// # Color Output
///
/// The CLI supports multiple color modes via `--colors`.
/// Colors are automatically disabled when output is piped or when the terminal doesn't
/// support ANSI escape codes.
#[derive(Parser, Debug)]
#[command(
    name = "sharp",
    version = crate::consts::VERSION,
    author,
    styles = CLAP_STYLING,
    about = "PHP#'s command: builds, formats, runs and publishes a project.",
    long_about = r#"
sharp is PHP#'s command.

It checks and compiles a project (`sharp build`), formats it (`sharp format`), publishes it (`sharp publish`) and
converts PHP into PHP# (`sharp convert`).

Get started by exploring the commands below!
"#
)]
pub struct CliArguments {
    /// The path to the workspace directory.
    ///
    /// This is the root directory of your project. If not specified, defaults to the current working directory.
    #[arg(long)]
    pub workspace: Option<PathBuf>,

    /// The path to the configuration file.
    ///
    /// This is the path to your `mago.toml` configuration file. If not specified, Mago will search for a `mago.toml` file in the workspace directory.
    /// If no configuration file is found, Mago will use default settings.
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// The PHP version to use for parsing and analysis.
    ///
    /// This should be a valid PHP version number (e.g., 8.0, 8.1).
    /// This value overrides the `php-version` setting in the configuration file and the `MAGO_PHP_VERSION` environment variable.
    #[arg(long)]
    pub php_version: Option<String>,

    /// The number of threads to use for linting, formatting, and analysis.
    ///
    /// If not specified, Mago will use all available logical CPUs.
    /// This value overrides the `threads` setting in the configuration file and the `MAGO_THREADS` environment variable.
    #[arg(long, global = true)]
    pub threads: Option<usize>,

    /// Allow using an unsupported PHP version.
    ///
    /// Use this flag to bypass the check for supported PHP versions. This is not recommended, as it may lead to unexpected behavior.
    #[arg(long, default_value_t = false)]
    pub allow_unsupported_php_version: bool,

    /// Silence the project version drift warning.
    ///
    /// Suppresses the warning emitted when the installed mago binary differs from the
    /// `version` pinned in `mago.toml`, as long as the drift is within the same major version.
    /// A major-version mismatch is *always* fatal and is not affected by this flag;
    /// the whole point of a major pin is to stop runs across incompatible config schemas.
    ///
    /// Can also be set via the `MAGO_NO_VERSION_CHECK` environment variable or
    /// `no-version-check = true` in `mago.toml`.
    #[arg(long, default_value_t = false)]
    pub no_version_check: bool,

    /// Disable all external extensions for this invocation.
    ///
    /// Useful for troubleshooting extension startup or behavior without
    /// changing the project configuration.
    #[arg(long, global = true, default_value_t = false)]
    pub no_extensions: bool,

    /// When to use colored output. Can be "auto", "always", or "never".
    ///
    /// - "auto": Use colors if the output is a terminal (default).
    /// - "always": Always use colors, even if the output is not a terminal.
    /// - "never": Never use colors.
    #[arg(long, default_value_t = ColorChoice::Auto)]
    pub colors: ColorChoice,

    /// The subcommand to execute.
    ///
    /// Use `mago <command> --help` to see detailed usage information for each command.
    #[clap(subcommand)]
    pub command: SharpCommand,
}

impl SharpCommand {
    /// Runs a command that reads no project: the one that prints a key or completions, and a verb a later slice builds.
    pub fn execute_without_a_project(&self) -> Option<Result<ExitCode, Error>> {
        match self {
            Self::Completions(command) => Some(GenerateCompletionsCommand { shell: command.shell }.execute()),
            Self::New(NewCommand { command: NewSubcommand::Key(_) }) => Some(GenerateKeyCommand.execute()),
            Self::New(NewCommand { command: NewSubcommand::Web(stub) }) => Some(Ok(stub.execute("new web", 2602))),
            Self::New(NewCommand { command: NewSubcommand::Console(stub) }) => {
                Some(Ok(stub.execute("new console", 2602)))
            }
            Self::Run(stub) => Some(Ok(stub.execute("run", 2601))),
            Self::Watch(stub) => Some(Ok(stub.execute("watch", 2601))),
            Self::Migrations(stub) => Some(Ok(stub.execute("migrations", 2602))),
            Self::Database(stub) => Some(Ok(stub.execute("database", 2602))),
            Self::Test(stub) => Some(Ok(stub.execute("test", 2602))),
            Self::Restore(stub) => Some(Ok(stub.execute("restore", 2603))),
            Self::Add(stub) => Some(Ok(stub.execute("add", 2603))),
            _ => None,
        }
    }
}

impl CliArguments {
    /// Parses the PHP version from command-line arguments.
    ///
    /// This method extracts and validates the `--php-version` argument if provided.
    /// The version string is parsed into a [`PHPVersion`] enum value that determines
    /// which language features are recognized during parsing and analysis.
    ///
    /// # Behavior
    ///
    /// - If `--php-version` is not provided, returns `Ok(None)`
    /// - If provided, attempts to parse the version string
    /// - Returns an error if the version string is invalid
    ///
    /// # Configuration Integration
    ///
    /// This method is called during configuration loading in [`run()`](crate::run).
    /// If a version is provided via CLI, it overrides the version from:
    /// - `MAGO_PHP_VERSION` environment variable
    /// - `php-version` in `mago.toml`
    /// - PHP version detected from `composer.json`
    /// - Default version
    ///
    /// # Returns
    ///
    /// - `Ok(Some(version))` if a valid version was provided
    /// - `Ok(None)` if no version was provided
    /// - `Err(Error::InvalidPHPVersion)` if the version string is malformed
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidPHPVersion`] when the version string cannot be parsed.
    /// Common causes include:
    /// - Invalid format (e.g., "8.x" instead of "8.0")
    /// - Non-existent version numbers (e.g., "9.0")
    /// - Malformed strings (e.g., "eight")
    pub fn get_php_version(&self) -> Result<Option<PHPVersion>, Error> {
        let Some(version) = &self.php_version else {
            return Ok(None);
        };

        match PHPVersion::from_str(version) {
            Ok(version) => Ok(Some(version)),
            Err(error) => Err(Error::InvalidPHPVersion(version.clone(), error)),
        }
    }
}
