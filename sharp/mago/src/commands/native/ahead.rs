//! Compiles a build's executable while the build still keeps its analysis, and reads what the last compile left while the
//! build still checks what changed. The executable takes its place once the whole build passed.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use mago_database::Database;
use mago_orchestrator::service::phase::Phase;
use mago_server::Server;

use super::Gathered;
use super::NativeCommand;
use super::Refused;
use super::again;
use super::again::Prepared;
use crate::commands::compile::Alongside;
use crate::commands::compile::Beside;
use crate::config::Configuration;

/// The executable of a build, compiled before the build ends.
#[derive(Debug)]
pub(crate) struct Ahead {
    command: NativeCommand,
    configuration: Configuration,
    reading: Mutex<Option<Alongside<Result<Prepared, String>>>>,
    gathering: Mutex<Option<Gathering>>,
    ended: Mutex<Option<Ended>>,
}

/// What a whole compile reads of the project, gathered from the files `of` the build.
#[derive(Debug)]
struct Gathering {
    of: Database<'static>,
    gathered: Alongside<Gathered>,
}

/// How the compile of a build's executable ended.
#[derive(Debug)]
pub(super) enum Ended {
    Done(Box<Done>),
    Refused(Refused),
    /// It did not compile for a reason that is none of the program's, so the build compiles it once more.
    Failed(String),
}

/// An executable that waits for its build to pass.
#[derive(Debug)]
pub(super) struct Done {
    /// The files it was compiled from.
    pub(super) of: Database<'static>,
    /// The hash of all it was compiled from.
    pub(super) inputs: [u8; 16],
    pub(super) executable: PathBuf,
}

/// Where the executable of the program with this `record` waits.
fn waiting(record: &Path) -> PathBuf {
    record.with_extension("ahead")
}

/// A build that did not pass leaves the last one's executable as it was.
impl Drop for Done {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.executable);
    }
}

impl Ahead {
    pub(super) const fn new(command: NativeCommand, configuration: Configuration) -> Self {
        Self { command, configuration, reading: Mutex::new(None), gathering: Mutex::new(None), ended: Mutex::new(None) }
    }

    /// How the compile ended. None when the build found nothing that changed.
    pub(super) fn ended(&self) -> Option<Ended> {
        self.ended.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn compile(&self, server: &Server, prepared: Result<Prepared, String>, record: &Path) -> Result<Ended, String> {
        let inputs = self.command.inputs(server.database(), &self.configuration);
        let (others, inputs) = inputs.map_err(|error| error.to_string())?;
        let done = Done { of: server.database().clone(), inputs, executable: waiting(record) };
        let objects = self.command.objects();
        let again =
            prepared.and_then(|prepared| again::compile(server, &self.configuration, others, prepared, &objects));
        match again {
            Ok((objects, libraries, ready)) => {
                self.command.link_parts(&objects, &libraries, &done.executable, &self.configuration, ready)?;
            }
            Err(why) => {
                tracing::debug!("Compiles the whole program, since {why}.");
                // It reads files of the library that the build does not, so it has its own copy of the analysis.
                let (mut command, mut whole) = (self.command.clone(), server.fork());
                let read = Phase::start("native read");
                let gathering = self.gathering.lock().unwrap_or_else(PoisonError::into_inner).take();
                let gathered = gathering
                    .filter(|gathering| gathering.of.shares_files_with(server.database()))
                    .and_then(|gathering| gathering.gathered.end());
                let written =
                    command.compile_whole(&mut whole, gathered, &self.configuration, read, Some(others), &objects);
                whole.leak();
                match written.map_err(|error| error.to_string())? {
                    Ok((written, libraries)) => {
                        command.link_written(&written?, &libraries, &done.executable, &self.configuration)?;
                    }
                    Err(refused) => return Ok(Ended::Refused(refused)),
                }
            }
        }

        Ok(Ended::Done(Box::new(done)))
    }
}

impl Beside for Ahead {
    fn read(&self) {
        let Some(record) = self.command.record.clone() else { return };
        // What an earlier run of this build compiled goes before the next takes its place.
        drop(self.ended());
        let (command, configuration) = (self.command.clone(), self.configuration.clone());
        let reading = Alongside::start("native-ahead", &self.configuration, move || {
            let ready = |libraries: &[_]| command.ready(libraries, &waiting(&record), &configuration);

            again::prepare(&record, &command.objects(), command.program.as_deref(), ready)
        });
        // With no thread for it, the compile after the build reads it.
        *self.reading.lock().unwrap_or_else(PoisonError::into_inner) = reading;
    }

    fn loaded(&self, database: &Database<'static>) {
        // The compile of an edit starts from the last one's record and gathers nothing.
        if self.command.record.as_deref().is_none_or(again::has_record) {
            return;
        }
        let (command, files) = (self.command.clone(), database.clone());
        let gathered = Alongside::start("native-gather", &self.configuration, move || command.gather(files));
        *self.gathering.lock().unwrap_or_else(PoisonError::into_inner) =
            gathered.map(|gathered| Gathering { of: database.clone(), gathered });
    }

    fn compile(&self, server: &Server) {
        let reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner).take();
        let (Some(reading), Some(record)) = (reading, &self.command.record) else { return };
        let Some(read) = reading.end() else { return };
        let ended = self.compile(server, read, record).unwrap_or_else(Ended::Failed);
        *self.ended.lock().unwrap_or_else(PoisonError::into_inner) = Some(ended);
    }
}
