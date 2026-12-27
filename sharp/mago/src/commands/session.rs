use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_session::folder;

/// How often the session looks whether its servers or itself are still used, and whether its folder is still there.
const LOOK: std::time::Duration = std::time::Duration::from_secs(1);

/// The background process of a project's folder, which runs its servers. The commands that need one start it.
#[derive(Parser, Debug)]
pub struct SessionCommand {
    /// The project's folder.
    pub root: PathBuf,
}

impl SessionCommand {
    pub fn execute(&self) -> ExitCode {
        match folder::serve(&self.root, Instant::now, || SystemClock.sleep(LOOK), folder::backend) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: the session of {} ended: {error}.", self.root.display());

                ExitCode::FAILURE
            }
        }
    }
}
