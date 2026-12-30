//! The native program of a project with no plain PHP, `bin/<platform>/<name>`, which `sharp build` writes and
//! `sharp run` starts. Only a build with the `native` feature holds it.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use clap::ColorChoice;
use walkdir::WalkDir;

use mago_database::process;

use crate::commands::native::NativeCommand;
use crate::config::Configuration;
use crate::error::Error;

pub(crate) struct NativeProject {
    pub(crate) executable: PathBuf,
    /// The folder of the libraries a native program links, `libexec/sharp/native` beside the `bin/` of this `sharp`.
    libraries: PathBuf,
    web: bool,
}

impl NativeProject {
    /// The native program of the project at `root`, or `None` where the project runs on the engine: a `sharp` with no
    /// native libraries beside it, or a project that holds plain PHP, its packages included.
    pub(crate) fn of(root: &Path) -> Option<Self> {
        let executable = std::env::current_exe().and_then(std::fs::canonicalize).ok()?;
        let libraries = executable.parent()?.parent()?.join("libexec").join("sharp").join("native");
        if !libraries.is_dir() || holds_plain_php(root) {
            return None;
        }
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);

        Some(Self {
            executable: root.join("bin").join(platform).join(name(root)),
            libraries,
            web: root.join("app/Web.sharp").is_file(),
        })
    }

    /// Compiles the project into its executable, as `sharp debug native` does.
    pub(crate) fn build(&self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        self.compile(configuration, color_choice, self.executable.clone(), false)
    }

    /// Compiles the program that runs the project's tests, and returns its path, or how `sharp` exits when it could not.
    pub(crate) fn build_tests(
        &self,
        configuration: Configuration,
        color_choice: ColorChoice,
    ) -> Result<Result<PathBuf, ExitCode>, Error> {
        let program = configuration.source.workspace.join(".sharp").join("native").join("tests");
        let code = self.compile(configuration, color_choice, program.clone(), true)?;

        Ok(if code == ExitCode::SUCCESS { Ok(program) } else { Err(code) })
    }

    fn compile(
        &self,
        configuration: Configuration,
        color_choice: ColorChoice,
        executable: PathBuf,
        tests: bool,
    ) -> Result<ExitCode, Error> {
        if let Some(folder) = executable.parent()
            && let Err(error) = std::fs::create_dir_all(folder)
        {
            eprintln!("error: sharp can't create {}: {error}.", folder.display());

            return Ok(ExitCode::FAILURE);
        }
        let system = match self.system() {
            Ok(system) => system,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        let runtime = if self.web && !tests { "libsharp_web.a" } else { "libsharp_runtime.a" };
        let command = NativeCommand {
            executable: executable.clone(),
            runtime: self.libraries.join(runtime),
            system,
            records: None,
            program: None,
            tests,
        };
        let code = command.execute(configuration, color_choice)?;
        // The object the linker read, which no one reads again.
        let _ = std::fs::remove_file(executable.with_extension("o"));

        Ok(code)
    }

    /// The command that starts the program in the project at `root`, listening at `listen` when it is a web app.
    pub(crate) fn command(&self, root: &Path, listen: Option<&str>) -> Command {
        let mut command = Command::new(&self.executable);
        if let Some(listen) = listen.filter(|_| self.web) {
            command.args(["--listen", listen]);
        }
        command.current_dir(root);

        command
    }

    /// Takes the place of `sharp` with `command`, and returns only when it could not start.
    pub(crate) fn start(mut command: Command) -> ExitCode {
        #[allow(clippy::disallowed_methods, reason = "exec starts no second process, so SPAWNING has nothing to hold")]
        let error = command.exec();
        eprintln!("error: sharp can't start the app: {error}.");

        ExitCode::FAILURE
    }

    /// The macOS SDK the linker reads, or on Linux the folder of musl's libraries, which ship with `sharp`'s own.
    fn system(&self) -> Result<PathBuf, String> {
        if !cfg!(target_os = "macos") {
            return Ok(self.libraries.clone());
        }
        let found = process::output(Command::new("xcrun").arg("--show-sdk-path"))
            .ok()
            .filter(|output| output.status.success())
            .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()));

        found.ok_or_else(|| "error: macOS's linker files are missing. Run xcode-select --install.".to_owned())
    }
}

/// Whether the project installs packages with plain PHP's `vendor/`, or holds a `.php` file under `app/`.
fn holds_plain_php(root: &Path) -> bool {
    root.join("vendor").is_dir()
        || WalkDir::new(root.join("app"))
            .into_iter()
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|extension| extension == "php"))
}

/// The last part of the name `sharp.toml` gives the project, as `shop` of `app/shop`, or else its folder's name.
fn name(root: &Path) -> String {
    let manifest = std::fs::read_to_string(root.join("sharp.toml")).ok();
    let table = manifest.and_then(|text| toml::from_str::<toml::Table>(&text).ok());
    let named = table
        .as_ref()
        .and_then(|table| table.get("workspace")?.get("name")?.as_str())
        .and_then(|name| name.rsplit('/').next())
        .filter(|name| !name.is_empty())
        .map(str::to_lowercase);
    let folder = || root.file_name().map(|name| name.to_string_lossy().into_owned());

    named.or_else(folder).unwrap_or_else(|| "app".to_owned())
}
