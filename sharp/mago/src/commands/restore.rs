use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use clap::Parser;
use mago_database::project::read_packages;
use mago_database::workspace::Scope;
use mago_packages::restore::Mode;

use crate::commands::packages;

/// The programs of the install a `sharp` runs from: an archive unpacks `bin/sharp` beside `libexec/sharp/`, which holds
/// the engine host, `php-http`, and Composer, so `sharp` finds them by its own path.
#[derive(Debug)]
pub struct Install {
    /// The engine's one host, which serves an app and runs a program.
    pub php_http: PathBuf,
    /// The Composer release the install pins.
    pub composer: PathBuf,
}

impl Install {
    /// The install the running `sharp` belongs to, or what `sharp` prints when its folder holds no install.
    pub fn find() -> Result<Self, String> {
        let executable = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(|error| format!("error: sharp can't find its own path: {error}"))?;
        let libexec = executable
            .parent()
            .and_then(Path::parent)
            .map(|root| root.join("libexec").join("sharp"))
            .ok_or_else(|| format!("error: {} is in no install folder.", executable.display()))?;
        let install = Self { php_http: libexec.join("php-http"), composer: libexec.join("composer.phar") };
        for program in [&install.php_http, &install.composer] {
            if !program.is_file() {
                return Err(format!(
                    "error: {} is missing, so {} is no install. Unpack the sharp release archive for this platform.",
                    program.display(),
                    executable.display()
                ));
            }
        }

        Ok(install)
    }

    /// The static library a native program links, sharp/runtime/web's for the server of a `web` app, and the folder of the system's libraries and start files it links with,
    /// which the install holds in `libexec/sharp/native`.
    #[cfg(feature = "native")]
    #[must_use]
    pub fn native(&self, web: bool) -> (PathBuf, PathBuf) {
        let folder = self.native_folder();

        (folder.join(if web { "libsharp_web.a" } else { "libmago_native.a" }), folder.join("system"))
    }

    /// The bitcode of sharp/runtime/browser, which the program of a web app's pages holds, and the archive of its
    /// compiler's own functions.
    #[cfg(feature = "native")]
    #[must_use]
    pub fn browser(&self) -> (PathBuf, PathBuf) {
        let folder = self.native_folder().join("browser");

        (folder.join("sharp_browser.bc"), folder.join("libcompiler_builtins.rlib"))
    }

    #[cfg(feature = "native")]
    fn native_folder(&self) -> PathBuf {
        self.php_http.parent().map_or_else(PathBuf::new, |libexec| libexec.join("native"))
    }

    /// The command that runs a program file on the install's engine host, which the caller gives the file and its arguments.
    pub fn program(&self) -> Command {
        let mut command = Command::new(&self.php_http);
        command.arg("run");

        command
    }

    /// Runs the install's Composer on the project in `workspace` with the install's engine, and exits as Composer does.
    pub fn composer(&self, workspace: &Path, arguments: &[&str]) -> ExitCode {
        let bootstrap = match composer_bootstrap() {
            Ok(bootstrap) => bootstrap,
            Err(error) => {
                eprintln!("error: sharp can't write Composer's start script: {error}.");

                return ExitCode::FAILURE;
            }
        };
        let status = mago_database::process::status(
            self.program()
                .arg(bootstrap)
                .arg(&self.composer)
                .args(arguments)
                .arg("--no-interaction")
                .current_dir(workspace)
                .env("COMPOSER_ALLOW_SUPERUSER", "1"),
        );
        match status {
            Ok(status) if status.success() => ExitCode::SUCCESS,
            Ok(_) => ExitCode::FAILURE,
            Err(error) => {
                eprintln!("error: sharp can't run {}: {error}", self.php_http.display());

                ExitCode::FAILURE
            }
        }
    }
}

/// The script that starts Composer's console application from the phar it is given as its first argument, as the phar's
/// `bin/composer` does, written to mago's cache folder when the file there differs.
fn composer_bootstrap() -> std::io::Result<PathBuf> {
    const SCRIPT: &str = include_str!("composer.php");
    let cache = mago_sharp_lean::cache_root(&crate::config::process_environment())?.join("composer");
    let script = cache.join("start.php");
    if std::fs::read_to_string(&script).is_ok_and(|current| current == SCRIPT) {
        return Ok(script);
    }
    std::fs::create_dir_all(&cache)?;
    std::fs::write(&script, SCRIPT)?;

    Ok(script)
}

/// Installs the project's packages: those `sharp.toml` lists as `sharp.lock` holds them, and otherwise those of its
/// `composer.lock`, with the Composer and the engine the install holds.
#[derive(Parser, Debug)]
#[command(name = "restore", about = "Install the project's packages")]
pub struct RestoreCommand {
    /// Stop when sharp.lock is missing or behind sharp.toml, rather than write it.
    #[arg(long, conflicts_with = "frozen")]
    pub locked: bool,

    /// Install sharp.lock as it is, and stop when it is missing.
    #[arg(long)]
    pub frozen: bool,
}

impl RestoreCommand {
    pub fn execute(&self, workspace: &Path) -> ExitCode {
        let mode = match (self.locked, self.frozen) {
            (true, _) => Mode::Locked,
            (_, true) => Mode::Frozen,
            _ => Mode::Update,
        };
        match mago_database::workspace::find(workspace) {
            Ok(Some(Scope::Root(found))) => return packages::exit(packages::restore_members(&found, None, mode)),
            Ok(Some(Scope::Member(found, index))) => {
                return packages::exit(packages::restore_members(&found, Some(index), mode));
            }
            Ok(_) => {}
            Err(message) => return packages::exit(Err(message)),
        }
        let restored = match read_packages(workspace) {
            Ok(Some(listed)) => packages::restore(workspace, &listed, mode),
            Ok(None) => match Install::find() {
                Ok(install) => return install.composer(workspace, &["install"]),
                Err(message) => {
                    eprintln!("{message}");

                    return ExitCode::FAILURE;
                }
            },
            Err(message) => Err(message),
        };
        packages::exit(restored)
    }
}
