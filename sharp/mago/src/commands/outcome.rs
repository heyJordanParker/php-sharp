use std::collections::BTreeMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use mago_analyzer::reach::TestHash;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::loader::Admits;
use mago_orchestrator::Orchestrator;
use mago_orchestrator::OrchestratorError;
use mago_server::Server;

use crate::commands::compile::Built;
use crate::commands::compile::Storing;
use crate::error::Error;

#[derive(Debug)]
pub struct CommandOutcome {
    pub exit_code: ExitCode,
    pub changed_files: BTreeMap<FileId, u64>,
    /// The line a whole-project compile prints once the run succeeds, which the command that follows prints last.
    pub summary: Option<String>,
    /// What the run keeps alive for the command that follows it in a `build`.
    pub(crate) carries: Carries,
}

/// What an analysis hands the linter and the guard of its `build`, so the build reads the project once.
#[derive(Debug, Default)]
pub(crate) struct Carries {
    /// Each file of the project the analysis read, but the builtin ones.
    pub(crate) files: Option<Arc<[Arc<File>]>>,
    /// Each test with the hash of what it can reach, for a `sharp test`.
    pub(crate) tests: Option<Vec<TestHash>>,
    /// The line the run printed when it found no issue at all, or none when it found one.
    pub(crate) found_none: Option<String>,
    /// The hash of the record the compile of the run keeps, which names everything the run read.
    pub(crate) record: Option<[u8; 16]>,
    /// The last whole build of the project, when everything it read is as it was, which the run then stands for.
    pub(crate) built: Option<Built>,
    /// The analysis the run left, for the compile that follows it to start from instead of restoring it again.
    pub(crate) server: Option<KeptServer>,
    /// What still stores the analysis, which the command that follows ends.
    pub(crate) storing: Option<Storing>,
}

/// What a command does once the build before it finds that something changed, while that build goes on.
#[derive(Clone)]
pub struct OnChange(Arc<dyn Fn() + Send + Sync>);

impl OnChange {
    pub(crate) fn new(starts: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(starts))
    }

    pub(crate) fn start(&self) {
        (self.0)();
    }
}

impl std::fmt::Debug for OnChange {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("OnChange")
    }
}

/// The analysis server of a run, which the command that follows takes over.
pub(crate) struct KeptServer(pub(crate) Server);

impl std::fmt::Debug for KeptServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("KeptServer")
    }
}

/// The database of the `files` an analysis read that `orchestrator`'s own walk of `workspace` lists.
///
/// A command that follows the analysis of one `build` reads it in place of walking the project again: the project's own
/// files when `include_externals` is unset, and the files of the `includes` too when it is set.
///
/// # Errors
///
/// Returns the error of an invalid `excludes` glob pattern.
pub(crate) fn database_of_files(
    orchestrator: &Orchestrator<'_>,
    workspace: &Path,
    include_externals: bool,
    files: &[Arc<File>],
) -> Result<Database<'static>, OrchestratorError> {
    let configuration = orchestrator.database_configuration(workspace, include_externals);
    let admits = Admits::new(&configuration).map_err(OrchestratorError::Database)?;
    let hosts = !orchestrator.config.paths.is_empty();
    let mut database = Database::new(configuration.into_static());
    for file in files {
        let Some(path) = file.path.as_deref() else {
            continue;
        };
        let listed = if file.file_type == FileType::Host { hosts } else { include_externals };
        if listed && admits.admits(path) {
            database.add(Arc::clone(file));
        }
    }

    Ok(database)
}

impl CommandOutcome {
    pub fn with_changes(
        exit_code: ExitCode,
        database: &impl DatabaseReader,
        file_ids: impl IntoIterator<Item = FileId>,
    ) -> Result<Self, Error> {
        let mut outcome = Self::from(exit_code);
        for file_id in file_ids {
            let file = database.get_ref(&file_id)?;
            let mut hasher = DefaultHasher::new();
            file.contents().hash(&mut hasher);
            outcome.changed_files.insert(file_id, hasher.finish());
        }

        Ok(outcome)
    }
}

impl From<ExitCode> for CommandOutcome {
    fn from(exit_code: ExitCode) -> Self {
        Self { exit_code, changed_files: BTreeMap::new(), summary: None, carries: Carries::default() }
    }
}
