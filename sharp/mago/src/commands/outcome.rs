use std::collections::BTreeMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::process::ExitCode;

use mago_database::DatabaseReader;
use mago_database::file::FileId;

use crate::error::Error;
use crate::extensions::HostsLease;

#[derive(Debug)]
pub struct CommandOutcome {
    pub exit_code: ExitCode,
    pub changed_files: BTreeMap<FileId, u64>,
    /// The line a whole-project compile prints once the run succeeds, which the command that follows prints last.
    pub summary: Option<String>,
    /// What the run keeps alive for the command that follows it in a `build`.
    pub(crate) carries: Carries,
}

/// What an analysis hands the linter and the guard of its `build`, so the build starts the extension hosts once.
#[derive(Debug, Default)]
pub(crate) struct Carries {
    pub(crate) hosts: Option<HostsLease>,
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
