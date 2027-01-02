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
//!
//! # Commands
//!
//! The `sharp` command's subcommands are [`commands::sharp::SharpCommand`]'s variants.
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

use clap::Parser;
use tracing::Level;
use tracing::enabled;
use tracing::level_filters::LevelFilter;
use tracing::trace;

use crate::commands::project::MigrationsCommand;
use crate::commands::project::MigrationsSubcommand;
use crate::commands::publish::PublishCommand;
use crate::commands::restore::RestoreCommand;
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

mod commands;
mod config;
mod consts;
mod container;
mod error;
mod extensions;
mod externs;
mod macros;
mod service;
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

/// The core of the `sharp` command: it parses `sharp`'s arguments, loads the project's configuration and dispatches to
/// the command.
#[inline(always)]
pub fn run_sharp(main_start: Instant) -> Result<ExitCode, Error> {
    // The tracing subscriber isn't set up until `initialize_logger` runs, so
    // any `enabled!(Level::TRACE)` checks *before* that point resolve against
    // the default (off) subscriber and elide their work as intended. Once the
    // logger is configured, subsequent checks in this function correctly
    // reflect the user's `MAGO_LOG` setting.

    let clap_start = Instant::now();
    let mut arguments = SharpArguments::parse();
    let clap_duration = clap_start.elapsed();

    // A command of a project runs from any folder inside it, and at a workspace's root on every member.
    let mut folder = commands::members::project_folder(arguments.workspace.as_deref());
    // `-p` runs the command in the project it names, as if it were run in that project's folder.
    if let Some(name) = commands::members::project_named(&arguments.command) {
        match commands::members::folder_of(&folder, name) {
            Ok(named) => {
                folder = named;
                arguments.workspace = None;
            }
            Err(message) => {
                eprintln!("error: {message}");

                return Ok(ExitCode::FAILURE);
            }
        }
    }
    match commands::members::at_the_root(&arguments.command, &folder) {
        Ok(Some(code)) => return Ok(code),
        Ok(None) => {}
        Err(message) => {
            eprintln!("error: {message}");

            return Ok(ExitCode::FAILURE);
        }
    }

    if let Some(result) = arguments.command.execute_without_a_project(arguments.workspace.as_deref()) {
        return result;
    }

    // Configure global color settings based on the color choice.
    // This must be done before initializing the logger or any other
    // component that uses colors.
    configure_colors(arguments.colors);

    let logger_start = Instant::now();
    // A test run prints what failed, so its build says only what is wrong.
    let level = match &arguments.command {
        SharpCommand::Test(test) if !test.no_run && !test.watch => LevelFilter::WARN,
        _ => LevelFilter::INFO,
    };
    initialize_logger(level, "MAGO_LOG", arguments.colors);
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
        mut command,
        ..
    } = arguments;

    // Run from a folder inside the project, the paths the command line names still start at the current folder.
    let workspace = match workspace {
        None if std::env::current_dir().is_ok_and(|current| current != folder) => {
            for path in commands::members::paths_named(&mut command) {
                *path = std::path::absolute(&*path).unwrap_or_else(|_| path.clone());
            }

            Some(folder)
        }
        named => named.inspect(|named| tracing::info!("Overriding workspace directory with {}.", named.display())),
    };

    // `sharp format` moves a project's `mago.toml` into its `composer.json` once, before it reads the settings.
    if let SharpCommand::Format(_) = &command {
        for line in move_mago_toml(workspace.as_deref().unwrap_or(&CURRENT_DIR))? {
            eprintln!("{line}");
        }
    }

    // A container image holds what its packages hold, so `sharp publish --container` installs them before it reads the
    // settings, which name the source files of each installed package.
    if let SharpCommand::Publish(PublishCommand { container: true, .. }) = &command {
        let folder = workspace.as_deref().unwrap_or(&CURRENT_DIR);
        let restored = (RestoreCommand { locked: false, frozen: false }).execute(folder);
        if restored != ExitCode::SUCCESS {
            return Ok(restored);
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

    // A project builds with the PHP# release it pins, so a sharp of another release refuses it.
    let workspace = configuration.source.workspace.clone();
    let required = match mago_database::project::read_requires_sharp(&workspace) {
        Ok(required) => required,
        Err(refused) => {
            eprintln!("error: {refused}");

            return Ok(ExitCode::FAILURE);
        }
    };
    // `sharp init` formats a project to move it, and replaces its pin with the release that runs.
    let moving = matches!(&command, SharpCommand::Format(command) if command.for_init);
    let locked = std::fs::read_to_string(workspace.join("composer.lock"))
        .ok()
        .and_then(|lock| version_check::composer_lock_pin(&lock));
    for pinned in required.iter().chain(locked.iter().filter(|_| !moving)) {
        match version_check::pin_refusal(pinned, consts::VERSION) {
            Ok(None) => {}
            Ok(Some(refusal)) => {
                // One release can be fetched. A range names none to fetch.
                if commands::toolchain::names_one_release(pinned) {
                    eprintln!("{}", commands::toolchain::run_pinned(pinned));
                } else {
                    eprintln!("{refusal}");
                }

                return Ok(ExitCode::FAILURE);
            }
            Err(refused) => {
                eprintln!("error: {refused}");

                return Ok(ExitCode::FAILURE);
            }
        }
    }

    if let Err(message) = commands::packages::refresh_neighbors(&workspace) {
        eprintln!("error: {message}");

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

    // `sharp init` asks only for the moves into the shape, and formats no file.
    if matches!(&command, SharpCommand::Format(command) if command.for_init) {
        return Ok(ExitCode::SUCCESS);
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
    // A command that builds the project first installs what a clone of it lacks.
    let builds = match &command {
        SharpCommand::Build(_)
        | SharpCommand::Watch(_)
        | SharpCommand::Test(_)
        | SharpCommand::Task(_)
        | SharpCommand::Database(_) => true,
        SharpCommand::Run(run) => !run.no_build,
        _ => false,
    };
    if builds && let Err(message) = commands::packages::restore_missing(&workspace) {
        eprintln!("error: {}", message.strip_prefix("error: ").unwrap_or(&message));

        return Ok(ExitCode::FAILURE);
    }
    let result = match command {
        SharpCommand::Build(cmd) => cmd.execute_and_say_how_long(configuration, arguments.colors),
        SharpCommand::Format(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Publish(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Convert(cmd) => cmd.execute(configuration, arguments.colors).map(|outcome| outcome.exit_code),
        SharpCommand::Move(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Show(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Read(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Search(cmd) => cmd.execute(configuration),
        SharpCommand::Graph(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Rename(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Test(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Run(cmd) => cmd.execute(configuration, arguments.colors),
        SharpCommand::Task(cmd) => Ok(cmd.execute(&configuration.source.workspace)),
        SharpCommand::Watch(cmd) => cmd.execute(configuration),
        SharpCommand::Database(DatabaseCommand { command: DatabaseSubcommand::Update(cmd) }) => {
            cmd.execute(configuration, arguments.colors)
        }
        SharpCommand::Database(DatabaseCommand { command: DatabaseSubcommand::Shell(cmd) }) => {
            Ok(cmd.execute(&configuration.source.workspace))
        }
        SharpCommand::Database(DatabaseCommand { command: DatabaseSubcommand::ConnUri(cmd) }) => {
            Ok(cmd.execute(&configuration.source.workspace))
        }
        SharpCommand::Database(DatabaseCommand { command: DatabaseSubcommand::Upgrade(cmd) }) => {
            Ok(cmd.execute(&configuration.source.workspace))
        }
        SharpCommand::Migrations(MigrationsCommand { command: MigrationsSubcommand::Add(cmd) }) => {
            cmd.execute_from_the_model(configuration, arguments.colors, SystemTime::now())
        }
        SharpCommand::Debug(DebugCommand { command }) => match command {
            DebugSubcommand::Cst(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::LibraryTests(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Machine(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Effects(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Extension(cmd) => cmd.execute(configuration),
            DebugSubcommand::ListFiles(cmd) => cmd.execute(configuration, arguments.colors),
            #[cfg(feature = "native")]
            DebugSubcommand::Native(cmd) => cmd.execute(configuration, arguments.colors),
            DebugSubcommand::Outline(_) => {
                unreachable!("The outline command should have been handled before this point.")
            }
        },
        SharpCommand::Completions(_)
        | SharpCommand::New(_)
        | SharpCommand::Init(_)
        | SharpCommand::Restore(_)
        | SharpCommand::Add(_)
        | SharpCommand::Remove(_)
        | SharpCommand::Update(_)
        | SharpCommand::List(_)
        | SharpCommand::Why(_)
        | SharpCommand::Guide(_)
        | SharpCommand::Auth(_)
        | SharpCommand::Session(_) => {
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
