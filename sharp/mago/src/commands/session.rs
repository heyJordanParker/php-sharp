use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_session::folder;

use crate::commands::supply;
use crate::commands::task;

/// How often the session looks whether its servers or itself are still used, and whether its folder is still there.
const LOOK: std::time::Duration = std::time::Duration::from_secs(1);

/// The background process of a project's folder, which runs its servers. The commands that need one start it.
#[derive(Parser, Debug)]
pub struct SessionCommand {
    /// The project's folder.
    pub root: PathBuf,

    /// Runs one command line of a service, in the folder it was started in, in place of the session.
    #[arg(long, value_name = "LINE")]
    pub run: Option<String>,
}

impl SessionCommand {
    pub fn execute(&self) -> ExitCode {
        if let Some(line) = &self.run {
            return task::run_line(line);
        }
        match folder::serve(&self.root, Instant::now, || SystemClock.sleep(LOOK), folder::backend) {
            Ok(()) => {
                // A deleted folder leaves nothing behind, so its session takes it off the list itself.
                supply::end_orphans();

                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: the session of {} ended: {error}.", self.root.display());

                ExitCode::FAILURE
            }
        }
    }
}
