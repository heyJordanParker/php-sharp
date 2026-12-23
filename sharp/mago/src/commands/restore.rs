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
/// the engine host, `php-http`, so `sharp` finds it by its own path.
#[derive(Debug)]
pub struct Install {
    /// The engine's one host, which serves an app and runs a program.
    pub php_http: PathBuf,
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
        let install = Self { php_http: libexec.join("php-http") };
        if !install.php_http.is_file() {
            return Err(format!(
                "error: {} is missing, so {} is no install. Unpack the sharp release archive for this platform.",
                install.php_http.display(),
                executable.display()
            ));
        }

        Ok(install)
    }

    /// The command that runs a program file on the install's engine host, which the caller gives the file and its arguments.
    pub fn program(&self) -> Command {
        let mut command = Command::new(&self.php_http);
        command.arg("run");

        command
    }
}

/// Installs the packages `sharp.toml` lists, as `sharp.lock` holds them.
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
        let restored = packages::refuse_composers(workspace).and_then(|()| match read_packages(workspace)? {
            Some(listed) => packages::restore(workspace, &listed, mode),
            None => Ok(()),
        });
        packages::exit(restored)
    }
}
