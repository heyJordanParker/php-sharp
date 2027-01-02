//! The `sharp` command: its arguments, over the global options every command reads.

use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;
use std::time::SystemTime;

use clap::ColorChoice;
use clap::CommandFactory;
use clap::Parser;
use clap::Subcommand;
use clap_complete::Shell;
use clap_complete::generate;

use mago_php_version::PHPVersion;

use crate::commands::CLAP_STYLING;
use crate::commands::add::AddCommand;
use crate::commands::auth::AuthCommand;
use crate::commands::build::BuildCommand;
use crate::commands::convert::ConvertCommand;
use crate::commands::cst::CstCommand;
use crate::commands::effects::EffectsCommand;
use crate::commands::extension::ExtensionCommand;
use crate::commands::fix::FixCommand;
use crate::commands::format::FormatCommand;
use crate::commands::generate_key::GenerateKeyCommand;
use crate::commands::graph::GraphCommand;
use crate::commands::guide::GuideCommand;
use crate::commands::init::InitCommand;
use crate::commands::library_tests::LibraryTestsCommand;
use crate::commands::list::ListCommand;
use crate::commands::list_files::ListFilesCommand;
use crate::commands::machine::MachineCommand;
use crate::commands::members::project_folder;
use crate::commands::r#move::MoveCommand;
use crate::commands::outcome::CommandOutcome;
use crate::commands::outline::OutlineCommand;
use crate::commands::project::CONSOLE;
use crate::commands::project::MigrationsCommand;
use crate::commands::project::MigrationsSubcommand;
use crate::commands::project::NewProjectCommand;
use crate::commands::project::TestCommand;
use crate::commands::project::WEB;
use crate::commands::publish::PublishCommand;
use crate::commands::read::ReadCommand;
use crate::commands::remove::RemoveCommand;
use crate::commands::rename::RenameCommand;
use crate::commands::restore::RestoreCommand;
use crate::commands::run::DatabaseCommand;
use crate::commands::run::RunCommand;
use crate::commands::search::SearchCommand;
use crate::commands::session::SessionCommand;
use crate::commands::show::ShowCommand;
use crate::commands::task::TaskCommand;
use crate::commands::update::UpdateCommand;
use crate::commands::watch::WatchCommand;
use crate::commands::why::WhyCommand;
use crate::config::Configuration;
use crate::error::Error;

/// Generates shell completions for the given shell.
#[derive(Parser, Debug)]
#[command(name = "completions", about = "Generate shell completions")]
pub struct CompletionsCommand {
    /// Select the shell for which the completions are generated.
    pub shell: Shell,
}

impl CompletionsCommand {
    pub fn execute(&self) -> Result<ExitCode, Error> {
        generate(self.shell, &mut SharpArguments::command(), "sharp", &mut io::stdout());

        Ok(ExitCode::SUCCESS)
    }
}

/// Prints a new key for the key ring `SHARP_KEYS`.
#[derive(Parser, Debug)]
#[command(
    name = "key",
    about = "Print a new key for SHARP_KEYS, which encrypts each Secret's stored form",
    long_about = r#"
The `key` command prints a new key for the key ring `SHARP_KEYS`: `<id>:<base64 of 32 random bytes>`, its id
8 hex characters. Put it first in `SHARP_KEYS`, as in `SHARP_KEYS=<new key>,<older key>`: a new `Secret` is encrypted
with the first key, and one encrypted with an older key still decrypts while the ring holds that key.
"#
)]
pub struct KeyCommand;

/// `sharp format`: every safe fix, then the formatter, until a pass changes nothing.
#[derive(Parser, Debug, Default)]
#[command(name = "format", about = "Apply every safe fix, then format the project")]
pub struct SharpFormatCommand {
    /// The project of the workspace to format, by its name.
    #[arg(long, short = 'p', value_name = "PROJECT", conflicts_with = "path")]
    pub project: Option<String>,

    /// Format these files and folders in place of the project's sources.
    #[arg(value_name = "PATH", conflicts_with_all = ["stdin_input_path", "staged"])]
    pub path: Vec<PathBuf>,

    /// Only move the PHP# files of a project `sharp init` is moving into its shape, whatever release it pins, since
    /// `init` replaces the pin.
    #[arg(long, hide = true)]
    pub for_init: bool,

    /// Fail when a source file is not formatted, printing `error: <file> would change: run sharp format.` for each.
    #[arg(long, conflicts_with_all = ["stdin_input_path", "staged"])]
    pub verify_no_changes: bool,

    /// Format the unsaved content of a file read from standard input, as the file at this path, and write it to
    /// standard output, for an editor.
    #[arg(long = "stdin-input", value_name = "PATH", conflicts_with = "staged")]
    pub stdin_input_path: Option<PathBuf>,

    /// Format the files staged in git and stage the formatted versions, for a pre-commit hook.
    #[arg(long)]
    pub staged: bool,
}

impl SharpFormatCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        if self.verify_no_changes || self.stdin_input_path.is_some() || self.staged {
            return FormatCommand {
                path: self.path,
                check: self.verify_no_changes,
                name_each_change: self.verify_no_changes,
                stdin_input: self.stdin_input_path.is_some(),
                stdin_filepath: self.stdin_input_path,
                staged: self.staged,
                ..FormatCommand::default()
            }
            .execute(configuration, color_choice);
        }

        FixCommand::every_tool(self.path).execute(configuration, color_choice).map(CommandOutcome::from)
    }
}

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
    /// **Usage**: `sharp format [--verify-no-changes] [PATH]...`
    #[command(name = "format")]
    Format(SharpFormatCommand),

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

    /// Move a `composer.json` project to a `sharp.toml`, once.
    ///
    /// **Usage**: `sharp init`
    #[command(name = "init")]
    Init(InitCommand),

    /// Generate shell completions for the given shell.
    ///
    /// **Usage**: `sharp completions <shell>`
    #[command(name = "completions")]
    Completions(CompletionsCommand),

    /// Build the project and run it.
    ///
    /// **Usage**: `sharp run [--urls <url>] [--no-build] [<file> [<argument>...]]`, where `<file>` is a .sharp program or a PHP script
    #[command(name = "run")]
    Run(RunCommand),

    /// Run the project and restart it when a file changes.
    ///
    /// **Usage**: `sharp watch [--urls <url>] [<file.sharp> [<argument>...]]`
    #[command(name = "watch")]
    Watch(WatchCommand),

    /// Add a migration.
    #[command(name = "migrations")]
    Migrations(MigrationsCommand),

    /// Update the database, open it, or print its address.
    ///
    /// **Usage**: `sharp database update`
    #[command(name = "database")]
    Database(DatabaseCommand),

    /// Run the project's tests.
    #[command(name = "test")]
    Test(TestCommand),

    /// Run a task from sharp.toml's [tasks], after the tasks it depends on, or list them.
    ///
    /// **Usage**: `sharp task [-p <project>] [--watch] [<name> [<argument>...]]`
    #[command(name = "task")]
    Task(TaskCommand),

    /// Install the project's packages.
    ///
    /// **Usage**: `sharp restore`
    #[command(name = "restore")]
    Restore(RestoreCommand),

    /// Add a package to the project.
    ///
    /// **Usage**: `sharp add package <name>`
    #[command(name = "add")]
    Add(AddCommand),

    /// Remove a package from the project.
    ///
    /// **Usage**: `sharp remove package <name>`
    #[command(name = "remove")]
    Remove(RemoveCommand),

    /// Update the project's packages.
    ///
    /// **Usage**: `sharp update [<name>]`
    #[command(name = "update")]
    Update(UpdateCommand),

    /// List the project's packages.
    ///
    /// **Usage**: `sharp list package [--outdated|--vulnerable]`
    #[command(name = "list")]
    List(ListCommand),

    /// Log in to a package registry.
    ///
    /// **Usage**: `sharp auth login <host>`
    #[command(name = "auth")]
    Auth(AuthCommand),

    /// Say why a package is installed.
    ///
    /// **Usage**: `sharp why <name>`
    #[command(name = "why")]
    Why(WhyCommand),

    /// Print how a part of the language works.
    ///
    /// **Usage**: `sharp guide [<topic>]`
    #[command(name = "guide")]
    Guide(GuideCommand),

    /// Show a declaration and every use of it.
    ///
    /// **Usage**: `sharp show <name>`
    #[command(name = "show")]
    Show(ShowCommand),

    /// Print whole files, of classes by their names or of paths.
    ///
    /// **Usage**: `sharp read <target>...`
    #[command(name = "read")]
    Read(ReadCommand),

    /// Find every line of the project that holds a pattern.
    ///
    /// **Usage**: `sharp search <pattern>...`
    #[command(name = "search")]
    Search(SearchCommand),

    /// Show what uses a declaration and what it reaches.
    ///
    /// **Usage**: `sharp graph <symbol>...`
    #[command(name = "graph")]
    Graph(GraphCommand),

    /// Rename a declaration and every use of it.
    ///
    /// **Usage**: `sharp rename <name> <new name>`
    #[command(name = "rename")]
    Rename(RenameCommand),

    /// Run a project's servers, which the commands that need one start.
    #[command(name = "session", hide = true)]
    Session(SessionCommand),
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

    /// Record what the standard library's tests call, for PHP#'s build.
    #[command(name = "library-tests", hide = true)]
    LibraryTests(LibraryTestsCommand),

    /// Check each `extern` line's `uses` against what a test run's calls ran.
    #[command(name = "effects")]
    Effects(EffectsCommand),

    /// Inspect or validate configured external extensions.
    #[command(name = "extension")]
    Extension(ExtensionCommand),

    /// List all files that will be processed.
    #[command(name = "list-files")]
    ListFiles(ListFilesCommand),

    /// Compile the project's console program to a native executable.
    #[cfg(feature = "native")]
    #[command(name = "native")]
    Native(crate::commands::native::NativeCommand),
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
    Key(KeyCommand),

    /// Create a web project.
    #[command(name = "web")]
    Web(NewProjectCommand),

    /// Create a console project.
    #[command(name = "console")]
    Console(NewProjectCommand),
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
/// 3. **Workspace Config** (`composer.json`)
/// 4. **Defaults** - lowest precedence
///
/// # Usage Pattern
///
/// The CLI follows this pattern in [`run()`](crate::run):
///
/// 1. Parse arguments into [`SharpArguments`] using [`Parser::parse()`]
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
pub struct SharpArguments {
    /// The path to the workspace directory.
    ///
    /// This is the root directory of your project. If not specified, defaults to the current working directory.
    #[arg(long)]
    pub workspace: Option<PathBuf>,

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
    /// Runs a command that reads no project: the one that prints a key, completions or the guide, writes a project or a migration, or installs packages.
    pub fn execute_without_a_project(&self, workspace: Option<&Path>) -> Option<Result<ExitCode, Error>> {
        match self {
            Self::Completions(command) => Some(command.execute()),
            Self::Session(command) => Some(Ok(command.execute())),
            Self::Guide(command) => Some(Ok(command.execute())),
            Self::New(NewCommand { command: NewSubcommand::Key(_) }) => Some(GenerateKeyCommand.execute()),
            Self::New(NewCommand { command: NewSubcommand::Web(command) }) => {
                Some(Ok(command.execute(WEB, &current_folder(workspace))))
            }
            Self::New(NewCommand { command: NewSubcommand::Console(command) }) => {
                Some(Ok(command.execute(CONSOLE, &current_folder(workspace))))
            }
            Self::Init(command) => Some(Ok(command.execute(&current_folder(workspace)))),
            Self::Migrations(MigrationsCommand { command: MigrationsSubcommand::Add(command) }) => {
                let folder = current_folder(workspace);

                (!command.scaffolds_from_a_model(&folder)).then(|| Ok(command.execute(&folder, SystemTime::now())))
            }
            Self::Restore(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            Self::Remove(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            Self::Update(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            Self::List(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            Self::Why(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            Self::Auth(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            Self::Add(command) => Some(Ok(command.execute(&project_folder(workspace)))),
            _ => None,
        }
    }
}

impl SharpArguments {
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
    /// - `require.php` in `composer.json`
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

/// The folder a command that reads no project works in: the workspace the command line names, or the current folder.
fn current_folder(workspace: Option<&Path>) -> PathBuf {
    workspace.map_or_else(|| std::env::current_dir().unwrap_or_default(), Path::to_path_buf)
}
