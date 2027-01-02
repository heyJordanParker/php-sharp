//! `sharp debug native`, which compiles a project's classes under `app/` to a native executable. Only a build with the `native`
//! feature holds it.

use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_database::project::this_platform;
use mago_native::link::Library;
use mago_native::link::System;

use crate::commands::compile::project_server;
use crate::commands::compile::restored_server;
use crate::commands::packages::project_name;
use crate::commands::program::Lowering;
use crate::commands::program::Request;
use crate::commands::program::lower;
use crate::commands::program::names_one_of;
use crate::commands::restore::Install;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;
use mago_database::project::Profile;
use mago_database::project::read_profile;
use mago_server::Server;

/// The file whose class's `main` method a console app runs.
const COMMANDS: &str = "app/Commands.sharp";

#[derive(Parser, Debug)]
pub struct NativeCommand {
    /// The executable to write.
    pub executable: PathBuf,

    /// sharp/runtime's static library, or for a web project sharp/runtime/web's.
    #[arg(long, value_name = "ARCHIVE")]
    pub runtime: PathBuf,

    /// The macOS SDK, or the folder of musl's `libc.a` and start files.
    #[arg(long, value_name = "FOLDER")]
    pub system: PathBuf,

    /// The class whose `value(line, value)` calls write the value, for `sharp/bin/spec`.
    #[arg(long, value_name = "CLASS")]
    pub records: Option<String>,

    /// The file whose class's `main` method the program runs in place of app/Commands.sharp, for `sharp/bin/spec`.
    #[arg(long, value_name = "FILE")]
    pub program: Option<String>,

    /// Writes the program that runs the project's tests, as `sharp test` reads it.
    #[arg(long)]
    pub tests: bool,

    /// Makes the program answer to the name `php` as PHP's command line does, which needs the interpreter's library as
    /// `--runtime`.
    #[arg(long)]
    pub answers_php: bool,

    /// Analyzes the project again from its files, where the analysis a build kept holds the standard library's files as
    /// they were before a native web program compiles its own of them.
    #[arg(skip)]
    pub fresh: bool,

    /// What `sharp.toml`'s profile asks, and the release profile for `sharp native` itself.
    #[arg(skip)]
    pub profile: Profile,
}

/// `sharp debug native-runtime`, which a build of the runtime runs once.
#[derive(Parser, Debug)]
pub struct NativeRuntimeCommand {
    /// The runtime's bitcode, as rustc writes it.
    pub bitcode: PathBuf,

    /// The folder to write into: the runtime's objects, those for the programs a panic ends where it stands, and the
    /// bitcode of what programs inline.
    pub folder: PathBuf,
}

impl NativeRuntimeCommand {
    pub fn execute(self) -> ExitCode {
        mago_native::llvm::split(&self.bitcode, &self.folder)
            .map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS)
    }
}

impl NativeCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        self.execute_from(None, configuration, color_choice)
    }

    /// Compiles from `server`, the analysis the build that just ran holds, or else from the one the last build left.
    pub(crate) fn execute_from(
        self,
        server: Option<Server>,
        mut configuration: Configuration,
        color_choice: ColorChoice,
    ) -> Result<ExitCode, Error> {
        // The tests are sources of the test program alone, as they are of `sharp test` alone.
        if self.tests {
            let tests = std::mem::take(&mut configuration.test_paths);
            configuration.source.paths.extend(tests);
        }
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        // The analysis the last build of the project left is the one this compile starts from, as `sharp build` does.
        let mut server = match server {
            Some(kept) if self.fresh => {
                kept.leak();
                project_server(&configuration, &orchestrator)?
            }
            Some(kept) => kept,
            None if self.fresh => project_server(&configuration, &orchestrator)?,
            None => restored_server(&configuration, &orchestrator)?.0,
        };
        let request = Request {
            tests: self.tests,
            folder: b"app/",
            program: self.program.as_deref(),
            records: self.records.as_deref(),
        };
        let (mut program, has_packages) = match lower(&mut server, &request)? {
            Ok(Lowering { program, has_packages }) => (program, has_packages),
            Err(refusal) => return Ok(refuse(&refusal.text())),
        };
        // Only a musl program links these libraries yet, so elsewhere their functions are as PHP's without them.
        let libraries: Vec<Library> = Library::ALL
            .into_iter()
            .filter(|library| cfg!(target_os = "linux") && names_one_of(server.database(), library.functions()))
            .collect();

        // A program of a project with packages starts as PHP's command line where its name is `php`, which its packages
        // start to run their own code.
        if self.answers_php
            && has_packages
            && let Some(main) = program.functions.get_mut(program.main.0)
        {
            let asks = mago_native::mir::Expression::Runtime(
                "sharp_php_command_line",
                mago_native::mir::Type::Bool,
                Vec::new(),
            );
            main.body.insert(0, mago_native::mir::Statement::Evaluate(asks));
        }
        let system = if cfg!(target_os = "macos") {
            System::MacOs { sdk: self.system }
        } else {
            System::Musl { libraries: self.system }
        };
        let object = self.executable.with_extension("o");
        let written = if mago_native::web::serves(&program) {
            mago_native::llvm::write_web_object(
                &program,
                &serde_json::to_vec(&configuration.server)?,
                &self.runtime,
                &object,
                self.profile.opt_level,
            )
        } else {
            mago_native::llvm::write_object(&program, &self.runtime, &object, self.profile.opt_level)
        };
        // The program exits or becomes another next, so the analysis is not freed piece by piece.
        server.leak();
        let linked = written.and_then(|ending| {
            mago_native::link::link(
                &object,
                &self.runtime,
                ending,
                &libraries,
                &system,
                &self.executable,
                self.profile.strip,
            )
        });

        Ok(linked.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS))
    }
}

/// The folder of `bin/` that holds this machine's executable, as `macos-arm64`.
fn bin_platform() -> &'static str {
    match this_platform() {
        "osx-arm64" => "macos-arm64",
        other => other,
    }
}

/// Whether the project at `root` is a console app: it has `app/Commands.sharp` and no `app/Web.sharp`.
pub(crate) fn is_console_project(root: &Path) -> bool {
    root.join(COMMANDS).is_file() && !root.join(mago_native::web::ENTRY).is_file()
}

/// The program the project's one executable starts: a console app's `app/Commands.sharp`, or else a web app's
/// `app/Web.sharp`.
pub(crate) fn executable_entry(root: &Path) -> Option<&'static str> {
    if is_console_project(root) {
        return Some(COMMANDS);
    }

    root.join(mago_native::web::ENTRY).is_file().then_some(mago_native::web::ENTRY)
}

/// The project's one executable for this machine, `bin/<platform>/<name>` in the project's folder, named after the project.
pub(crate) fn project_executable(root: &Path) -> PathBuf {
    let named = project_name(root).unwrap_or_default();
    let name = named.rsplit('/').next().filter(|name| !name.is_empty()).map(str::to_owned);
    let name = name
        .or_else(|| root.file_name().map(|folder| folder.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "app".to_owned());

    root.join("bin").join(bin_platform()).join(name)
}

/// Compiles the program `entry` of the project at `root` from `server`, the analysis the build that just ran holds, into
/// the project's one executable, and says where it is and how big.
pub(crate) fn write_project_executable(
    install: &Install,
    root: &Path,
    entry: &str,
    server: Option<Server>,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let executable = project_executable(root);
    let publishing = configuration.publishing;
    let with_packages = configuration.source.includes.first().is_some_and(|vendor| root.join(vendor).is_dir());
    let code = compile_into(install, root, &executable, entry, server, configuration, color_choice)?;
    if code != ExitCode::SUCCESS {
        return Ok(code);
    }
    // The object the linker read is no part of what the project ships.
    std::fs::remove_file(executable.with_extension("o")).ok();
    // A project with packages has the file answer to `php` too, where a package starts PHP's command line.
    if with_packages && let Err(message) = link_php(&executable) {
        eprintln!("error: {message}");

        return Ok(ExitCode::FAILURE);
    }
    let bytes = std::fs::metadata(&executable).map_or(0, |written| written.len());
    let megabytes = bytes as f64 / 1_000_000.0;
    if !publishing {
        let shown = executable.strip_prefix(root).unwrap_or(&executable);
        tracing::info!("Built {}, {megabytes:.1} MB.", shown.display());

        return Ok(ExitCode::SUCCESS);
    }
    match link_published(root, &executable, with_packages) {
        Ok(link) => {
            let shown = link.strip_prefix(root).unwrap_or(&link);
            tracing::info!("Published {}, {megabytes:.1} MB.", shown.display());

            Ok(ExitCode::SUCCESS)
        }
        Err(message) => {
            eprintln!("error: {message}");

            Ok(ExitCode::FAILURE)
        }
    }
}

/// Links `php` beside the executable to it, which replaces the link of an earlier build.
fn link_php(executable: &Path) -> Result<(), String> {
    let link = executable.with_file_name("php");
    match std::fs::symlink_metadata(&link) {
        Ok(found) if found.file_type().is_symlink() => std::fs::remove_file(&link)
            .map_err(|error| format!("{} could not be replaced: {error}.", link.display()))?,
        Ok(_) => {
            return Err(format!("{} is the project's own file, so sharp can't link the app there.", link.display()));
        }
        Err(_) => {}
    }
    let target = Path::new(executable.file_name().unwrap_or_default());

    std::os::unix::fs::symlink(target, &link)
        .map_err(|error| format!("{} could not be linked to {}: {error}.", link.display(), target.display()))
}

/// Links the published app by its own name, `bin/<name>`, to the executable of this machine's platform, and by the name
/// `php` where the project has packages, and gives the link by its own name. A file of the project's own at either name
/// stays, and refuses the publish.
fn link_published(root: &Path, executable: &Path, with_packages: bool) -> Result<PathBuf, String> {
    let name = executable.file_name().unwrap_or_default();
    let mut names = vec![name];
    if with_packages {
        names.push(std::ffi::OsStr::new("php"));
    }
    let mut own = root.join("bin").join(name);
    for held in names {
        let link = root.join("bin").join(held);
        match std::fs::symlink_metadata(&link) {
            Ok(found) if found.file_type().is_symlink() => {
                std::fs::remove_file(&link)
                    .map_err(|error| format!("{} could not be replaced: {error}.", link.display()))?;
            }
            Ok(_) => {
                return Err(format!(
                    "{} is the project's own file, so sharp publish can't link the app there. Move it away.",
                    link.display()
                ));
            }
            Err(_) => {}
        }
        let target = Path::new(bin_platform()).join(held);
        std::os::unix::fs::symlink(&target, &link)
            .map_err(|error| format!("{} could not be linked to {}: {error}.", link.display(), target.display()))?;
        if held == name {
            own = link;
        }
    }

    Ok(own)
}

/// Compiles the program `file` of the project at `root` into `executable`, linking the install's runtime.
pub(crate) fn compile_into(
    install: &Install,
    root: &Path,
    executable: &Path,
    file: &str,
    server: Option<Server>,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let (runtime, system) = install.native(file == mago_native::web::ENTRY);
    for held in [&runtime, &system] {
        if !held.exists() {
            eprintln!("error: {} is missing, so this install can't build a program.", held.display());

            return Ok(ExitCode::FAILURE);
        }
    }
    if let Some(folder) = executable.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        eprintln!("error: {} could not be written: {error}.", folder.display());

        return Ok(ExitCode::FAILURE);
    }
    let program = Path::new(file).strip_prefix(root).unwrap_or(Path::new(file));
    let profile = match read_profile(root, configuration.publishing) {
        Ok(profile) => profile,
        Err(message) => {
            eprintln!("error: {message}");

            return Ok(ExitCode::FAILURE);
        }
    };
    let compile = NativeCommand {
        executable: executable.to_path_buf(),
        runtime,
        system,
        records: None,
        program: Some(program.to_string_lossy().into_owned()),
        tests: false,
        answers_php: true,
        fresh: file == mago_native::web::ENTRY,
        profile,
    };

    compile.execute_from(server, configuration, color_choice)
}

/// Whether a file of the project or of its packages names one of `functions`, as code or in a string.

fn refuse(message: &str) -> ExitCode {
    eprintln!("error: {message}");

    ExitCode::FAILURE
}
