//! Mago - The Oxidized PHP Toolchain
//!
//! A blazing fast linter, formatter, and static analyzer for PHP, written in Rust.
//!
//! # Architecture
//!
//! The CLI is organized into several layers:
//!
//! - **Command Layer** ([`commands`]): Command-line interface and argument parsing
//! - **Configuration Layer** ([`config`]): Loading and merging configuration from files and environment
//! - **Service Layer** ([`service`]): Business logic for analysis, linting, formatting, and guarding
//! - **Baseline Layer** ([`baseline`]): Issue baseline management for incremental adoption
//!
//! # Commands
//!
//! Mago provides several commands for different tasks:
//!
//! - `mago config`: Display the current configuration
//! - `mago lint`: Run linting rules on PHP code
//! - `mago analyze`: Perform static analysis
//! - `mago format`: Format PHP code
//! - `mago guard`: Enforce architectural rules
//! - `mago cst`: Display the concrete syntax tree
//! - `mago list-files`: List all files that would be processed
//! - `mago self-update`: Update Mago to the latest version
//! - `mago generate-completions`: Generate shell completion scripts
//!
//! # Configuration
//!
//! Configuration is loaded from multiple sources in order of precedence:
//!
//! 1. Command-line arguments
//! 2. Environment variables (prefixed with `MAGO_`)
//! 3. `composer.json` in the project directory
//! 4. Built-in defaults
//!
//! # Error Handling
//!
//! The CLI uses a custom [`Error`] type that provides detailed error messages and appropriate
//! exit codes. All errors are logged using the [`tracing`] framework before exiting.

use std::process::ExitCode;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use clap::CommandFactory;
use clap::Parser;
use tracing::Level;
use tracing::enabled;
use tracing::level_filters::LevelFilter;
use tracing::trace;

use crate::commands::CliArguments;
use crate::commands::MagoCommand;
use crate::commands::project::MigrationsCommand;
use crate::commands::project::MigrationsSubcommand;
use crate::commands::run::DatabaseCommand;
use crate::commands::run::DatabaseSubcommand;
use crate::commands::sharp::DebugCommand;
use crate::commands::sharp::DebugSubcommand;
use crate::commands::sharp::SharpArguments;
use crate::commands::sharp::SharpCommand;
use crate::config::CliOverrides;
use crate::config::Configuration;
use crate::config::move_mago_toml;
use crate::config::process_environment;
use crate::consts::CURRENT_DIR;
use crate::utils::configure_colors;
use crate::utils::logger::initialize_logger;

mod baseline;
mod commands;
mod config;
mod consts;
mod error;
mod extensions;
mod externs;
mod macros;
mod service;
mod updater;
mod utils;
mod version_check;

pub use crate::error::Error;

/// Exit code for tool errors (configuration errors, parse errors, etc.)
///
/// This is distinct from `ExitCode::FAILURE` (1) which indicates issues were found.
/// Exit code 2 indicates the tool itself failed to complete its operation.
pub const EXIT_CODE_ERROR: u8 = 2;

#[cfg(all(
    not(feature = "dhat-heap"),
    any(target_os = "macos", target_os = "windows", target_env = "musl", target_env = "gnu")
))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Core application logic for the Mago CLI.
///
/// This function handles the complete lifecycle of a Mago command:
///
/// 1. **Parse Arguments**: Uses [`clap`] to parse command-line arguments
/// 2. **Initialize Logging**: Sets up the tracing subscriber based on environment and flags
/// 3. **Handle Self-Update**: Special case for the self-update command (no config needed)
/// 4. **Load Configuration**: Merges configuration from files, environment, and arguments
/// 5. **Validate PHP Version**: Ensures the configured PHP version is supported
/// 6. **Initialize Thread Pool**: Configures Rayon for parallel processing
/// 7. **Execute Command**: Dispatches to the appropriate command handler
///
/// # Returns
///
/// - `Ok(ExitCode)` if the command completed (success or expected failure)
/// - `Err(Error)` if an unexpected error occurred
///
/// # Errors
///
/// Returns [`Error`] for various failure conditions:
///
/// - Invalid command-line arguments
/// - Configuration file parsing errors
/// - Unsupported PHP version
/// - Thread pool initialization failure
/// - Command execution errors
#[inline(always)]
pub fn run(main_start: Instant) -> Result<ExitCode, Error> {
    // The tracing subscriber isn't set up until `initialize_logger` runs, so
    // any `enabled!(Level::TRACE)` checks *before* that point resolve against
    // the default (off) subscriber and elide their work as intended. Once the
    // logger is configured, subsequent checks in this function correctly
    // reflect the user's `MAGO_LOG` setting.

    let clap_start = Instant::now();
    let arguments = CliArguments::parse();
    let clap_duration = clap_start.elapsed();

    if matches!(arguments.command, MagoCommand::Version) {
        print!("{}", CliArguments::command().render_version());

        return Ok(ExitCode::SUCCESS);
    }

    // Configure global color settings based on the color choice.
    // This must be done before initializing the logger or any other
    // component that uses colors.
    configure_colors(arguments.colors);

    let logger_start = Instant::now();
    initialize_logger(LevelFilter::INFO, "MAGO_LOG", arguments.colors);
    let logger_duration = logger_start.elapsed();

    // From here on `enabled!(Level::TRACE)` reflects the real subscriber.
    let trace_enabled = enabled!(Level::TRACE);
    let pre_logger_elapsed =
        if trace_enabled { main_start.elapsed() - clap_duration - logger_duration } else { Duration::ZERO };

    let php_version = arguments.get_php_version()?;
    let CliArguments {
        workspace,
        threads,
        allow_unsupported_php_version,
        no_version_check,
        no_extensions,
        command,
        ..
    } = arguments;

    let config_load_start = trace_enabled.then(Instant::now);
    let configuration = match Configuration::load(
        CliOverrides {
            workspace,
            php_version,
            threads,
            allow_unsupported_php_version,
            no_version_check,
            no_extensions,
        },
        process_environment(),
    ) {
        Err(refused @ Error::MagoTomlKeyDeleted(_)) => {
            eprintln!("error: {refused}");

            return Ok(ExitCode::FAILURE);
        }
        loaded => loaded?,
    };
    let config_load_duration = config_load_start.map(|s| s.elapsed()).unwrap_or_default();

    // An outline reads the project's configuration only to find its saved analysis, so it checks no versions.
    if let MagoCommand::Outline(command) = &command {
        return Ok(command.execute(&configuration, threads));
    }

    if let MagoCommand::SelfUpdate(cmd) = command {
        let pin = std::fs::read_to_string(configuration.source.workspace.join("composer.lock"))
            .ok()
            .and_then(|lock| version_check::composer_lock_pin(&lock));

        return commands::self_update::execute(cmd, pin);
    }

    configuration.check_versions()?;

    let rayon_init_start = trace_enabled.then(Instant::now);
    rayon::ThreadPoolBuilder::new()
        .num_threads(configuration.threads)
        .stack_size(configuration.stack_size)
        .build_global()?;
    let rayon_init_duration = rayon_init_start.map(|s| s.elapsed()).unwrap_or_default();

    if trace_enabled {
        trace!("Process startup (dyld and runtime init) took {:?}.", pre_logger_elapsed);
        trace!("CLI arguments parsed in {:?}.", clap_duration);
        trace!("Logger initialized in {:?}.", logger_duration);
        trace!("Configuration loaded in {:?}.", config_load_duration);
        trace!("Rayon thread pool built in {:?}.", rayon_init_duration);
        trace!("Ready to dispatch command after {:?}.", main_start.elapsed());
    }

    let command_start = trace_enabled.then(Instant::now);
    let environment = configuration.environment.clone();
    let result = match command {
        MagoCommand::Config(cmd) => cmd.execute(configuration),
        MagoCommand::Extension(cmd) => cmd.execute(configuration),
        MagoCommand::ListFiles(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::Lint(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::Format(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::Fix(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::Cst(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::Analyze(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::Compile(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::Publish(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::LibraryCode(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::Convert(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::Move(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::Machine(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::Effects(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::Guard(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        MagoCommand::InspectBaseline(cmd) => cmd.execute(configuration, arguments.colors),
        MagoCommand::GenerateCompletions(cmd) => cmd.execute(),
        MagoCommand::GenerateKey(cmd) => cmd.execute(),
        MagoCommand::SelfUpdate(_) => {
            unreachable!("The self-update command should have been handled before this point.")
        }
        MagoCommand::Version => {
            unreachable!("The version command should have been handled before this point.")
        }
        MagoCommand::Outline(_) => {
            unreachable!("The outline command should have been handled before this point.")
        }
    };

    if let Some(start) = command_start {
        trace!("Command finished in {:?}.", start.elapsed());
        trace!("Total time spent inside main so far: {:?}.", main_start.elapsed());
    }
    commands::compile::clean_hosts(&environment, SystemTime::now());

    result
}

/// The core of the `sharp` command, as [`run`] is the core of `mago`: it parses `sharp`'s arguments, loads the
/// project's configuration and dispatches to the command.
#[inline(always)]
pub fn run_sharp(main_start: Instant) -> Result<ExitCode, Error> {
    // The tracing subscriber isn't set up until `initialize_logger` runs, so
    // any `enabled!(Level::TRACE)` checks *before* that point resolve against
    // the default (off) subscriber and elide their work as intended. Once the
    // logger is configured, subsequent checks in this function correctly
    // reflect the user's `MAGO_LOG` setting.

    let clap_start = Instant::now();
    let arguments = SharpArguments::parse();
    let clap_duration = clap_start.elapsed();

    if let Some(result) = arguments.command.execute_without_a_project(arguments.workspace.as_deref()) {
        return result;
    }

    // Configure global color settings based on the color choice.
    // This must be done before initializing the logger or any other
    // component that uses colors.
    configure_colors(arguments.colors);

    let logger_start = Instant::now();
    initialize_logger(LevelFilter::INFO, "MAGO_LOG", arguments.colors);
    let logger_duration = logger_start.elapsed();

    // From here on `enabled!(Level::TRACE)` reflects the real subscriber.
    let trace_enabled = enabled!(Level::TRACE);
    let pre_logger_elapsed =
        if trace_enabled { main_start.elapsed() - clap_duration - logger_duration } else { Duration::ZERO };

    let php_version = arguments.get_php_version()?;
    let SharpArguments {
        workspace,
        threads,
        allow_unsupported_php_version,
        no_version_check,
        no_extensions,
        command,
        ..
    } = arguments;

    // `sharp format` moves a project's `mago.toml` into its `composer.json` once, before it reads the settings.
    if let SharpCommand::Format(_) = &command {
        for line in move_mago_toml(workspace.as_deref().unwrap_or(&CURRENT_DIR))? {
            eprintln!("{line}");
        }
    }

    let config_load_start = trace_enabled.then(Instant::now);
    let overrides = CliOverrides {
        workspace,
        php_version,
        threads,
        allow_unsupported_php_version,
        no_version_check,
        no_extensions,
    };
    let mut configuration = match Configuration::load(overrides.clone(), process_environment()) {
        Err(refused @ Error::MagoTomlKeyDeleted(_)) => {
            eprintln!("error: {refused}");

            return Ok(ExitCode::FAILURE);
        }
        loaded => loaded?,
    };
    let config_load_duration = config_load_start.map(|s| s.elapsed()).unwrap_or_default();

    // An outline reads the project's configuration only to find its saved analysis, so it checks no versions.
    if let SharpCommand::Debug(DebugCommand { command: DebugSubcommand::Outline(command) }) = &command {
        return Ok(command.execute(&configuration, threads));
    }

    configuration.check_versions()?;

    // A project builds with the PHP# release its lock pins, so a sharp of another release refuses it.
    let workspace = configuration.source.workspace.clone();
    if let Some(refusal) = std::fs::read_to_string(workspace.join("composer.lock"))
        .ok()
        .and_then(|lock| version_check::composer_lock_pin(&lock))
        .and_then(|pinned| version_check::pin_refusal(&pinned, consts::VERSION))
    {
        eprintln!("{refusal}");

        return Ok(ExitCode::FAILURE);
    }

    let rayon_init_start = trace_enabled.then(Instant::now);
    rayon::ThreadPoolBuilder::new()
        .num_threads(configuration.threads)
        .stack_size(configuration.stack_size)
        .build_global()?;
    let rayon_init_duration = rayon_init_start.map(|s| s.elapsed()).unwrap_or_default();

    // `sharp format` brings the project to its shape first, spec section 35, making each change a `project-shape` error
    // names, as `cargo fix` applies the compiler's suggestions, and reads the settings again after each round. A change
    // only a person can make stays the build's error.
    if let SharpCommand::Format(_) = &command {
        for _ in 0..4 {
            let fixes = commands::compile::project_shape_fixes(&configuration)?;
            let lines = commands::project_shape::apply(&configuration.source.workspace, &fixes)
                .map_err(Error::WritingConfiguration)?;
            if lines.is_empty() {
                break;
            }
            for line in lines {
                eprintln!("{line}");
            }
            configuration = Configuration::load(overrides.clone(), process_environment())?;
        }
    }

    if trace_enabled {
        trace!("Process startup (dyld and runtime init) took {:?}.", pre_logger_elapsed);
        trace!("CLI arguments parsed in {:?}.", clap_duration);
        trace!("Logger initialized in {:?}.", logger_duration);
        trace!("Configuration loaded in {:?}.", config_load_duration);
        trace!("Rayon thread pool built in {:?}.", rayon_init_duration);
        trace!("Ready to dispatch command after {:?}.", main_start.elapsed());
    }

    let command_start = trace_enabled.then(Instant::now);
    let environment = configuration.environment.clone();
    let result = match command {
        SharpCommand::Build(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Format(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Publish(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Convert(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Move(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Test(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Run(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Watch(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Database(DatabaseCommand { command: DatabaseSubcommand::Update(cmd) }) => {
            cmd.execute(configuration, arguments.colors)
        }
        SharpCommand::Migrations(MigrationsCommand { command: MigrationsSubcommand::Add(cmd) }) => {
            cmd.execute_from_the_model(configuration, arguments.colors, SystemTime::now())
        }
        SharpCommand::Debug(DebugCommand { command }) => match command {
            DebugSubcommand::Cst(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Machine(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Effects(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Extension(cmd) => cmd.execute(configuration),
            DebugSubcommand::ListFiles(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Outline(_) => {
                unreachable!("The outline command should have been handled before this point.")
            }
        },
        SharpCommand::Completions(_) | SharpCommand::New(_) | SharpCommand::Restore(_) | SharpCommand::Add(_) => {
            unreachable!("A command that reads no project should have been handled before this point.")
        }
    };

    if let Some(start) = command_start {
        trace!("Command finished in {:?}.", start.elapsed());
        trace!("Total time spent inside main so far: {:?}.", main_start.elapsed());
    }
    commands::compile::clean_hosts(&environment, SystemTime::now());

    result
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::c_void;
    use std::mem::MaybeUninit;
    use std::ptr;

    /// Shrinks the `Vec<u8>` that `bytes` points to from 64 bytes to 48, as the thread's first call into the allocator.
    extern "C" fn shrink(bytes: *mut c_void) -> *mut c_void {
        // SAFETY: the test passes a pointer to its own vector and joins this thread before it reads the vector again.
        let bytes = unsafe { &mut *bytes.cast::<Vec<u8>>() };
        bytes.shrink_to(48);

        ptr::null_mut()
    }

    /// A thread's first call into the allocator can be a realloc of memory another thread allocated, as when rustls's
    /// read thread first resizes its buffer during Lean's download (#1088). mimalloc 3.3.2 leaves a thread's heap NULL
    /// until its first malloc, and a realloc that keeps its block reads that heap unchecked, so such a thread crashed
    /// with SIGSEGV. The thread is a POSIX one, because a Rust thread's start allocates before its closure runs.
    #[test]
    fn a_thread_whose_first_allocation_resizes_memory_from_another_thread_runs() {
        let mut bytes = Vec::<u8>::with_capacity(64);
        bytes.push(1);

        let mut thread = MaybeUninit::<libc::pthread_t>::uninit();
        // SAFETY: `shrink` reads only `bytes`, which outlives the thread, since the join below waits for it.
        unsafe {
            let argument = ptr::from_mut(&mut bytes).cast::<c_void>();
            assert_eq!(libc::pthread_create(thread.as_mut_ptr(), ptr::null(), shrink, argument), 0);
            assert_eq!(libc::pthread_join(thread.assume_init(), ptr::null_mut()), 0);
        }

        assert_eq!((bytes.len(), bytes.capacity()), (1, 48));
    }
}
