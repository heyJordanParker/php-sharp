//! What `sharp rename` and `sharp move` share: the stored analysis, the check that an edit keeps the build as it is,
//! and the writing of its files.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs::File as Lock;
use std::path::PathBuf;
use std::sync::Arc;

use clap::ColorChoice;

use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::loader::mark_sharp_file;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_server::Server;
use mago_sharp_bridge::unit;

use crate::commands::compile::WRITE_LOCK;
use crate::commands::compile::restored_server;
use crate::commands::compile::whole_workspace;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::write_by_rename;

/// The project an edit reads, analyzed as its files stand, under the build's lock, so two edits, or an edit and a
/// build, take turns.
pub(crate) struct Project {
    pub(crate) server: Server,
    issues: IssueCollection,
    _lock: Lock,
}

/// Each file an edit changes, with its new contents.
pub(crate) type Files = Vec<(Arc<File>, Vec<u8>)>;

/// The files an edit changes, with their new contents, and each one it takes to another path.
pub(crate) struct Change {
    pub(crate) files: Files,
    /// The path a file has and takes.
    pub(crate) moved: Vec<(PathBuf, PathBuf)>,
}

impl Project {
    /// Loads the stored analysis and brings the files that changed up to date.
    pub(crate) fn load(configuration: &Configuration, color_choice: ColorChoice) -> Result<Self, Error> {
        let folder = configuration.source.workspace.join(unit::COMPILED_FOLDER);
        let lock = mago_database::lock::exclusive(&folder.join(WRITE_LOCK))?;
        let orchestrator = whole_workspace(configuration, color_choice, false)?;
        let (mut server, _) = restored_server(configuration, &orchestrator, None)?;
        server.keep_restored_analysis();
        let issues = server.analyze_changed()?.issues;

        Ok(Self { server, issues, _lock: lock })
    }

    /// Makes `change` in memory and analyzes it, and says why it can't be made, when it brings errors.
    pub(crate) fn refusal(&mut self, configuration: &Configuration, change: &Change) -> Result<Option<String>, Error> {
        let mut renamed = BTreeMap::new();
        let mut changed = Vec::new();
        for (file, contents) in &change.files {
            let to = file.path.as_ref().and_then(|path| change.moved.iter().find(|(from, _)| from == path));
            let Some((_, to)) = to else {
                self.server.database_mut().update(file.id, Cow::Owned(contents.clone()));
                changed.push(file.id);
                continue;
            };
            let name = to.strip_prefix(&configuration.source.workspace).unwrap_or(to);
            let name = name.to_string_lossy().replace('\\', "/").into_bytes();
            let mut moved = File::new(Cow::Owned(name), file.file_type, Some(to.clone()), Cow::Owned(contents.clone()));
            mark_sharp_file(&mut moved, &configuration.source.workspace);
            self.server.database_mut().delete(file.id);
            let id = self.server.database_mut().add(moved);
            renamed.insert(id, file.id);
            changed.extend([file.id, id]);
        }
        let after = self.server.analyze_incremental(&changed)?.issues;

        Ok(new_errors(&self.server, &self.issues, &after, &renamed).map(|errors| format!("{errors}\nNo file changed.")))
    }
}

impl Change {
    /// Writes each file by renaming a finished copy over it, and deletes the path a moved file had.
    pub(crate) fn write(&self) -> Result<(), Error> {
        for (file, contents) in &self.files {
            let Some(path) = &file.path else {
                continue;
            };
            match self.moved.iter().find(|(from, _)| from == path) {
                Some((from, to)) => {
                    write_by_rename(to, contents)?;
                    std::fs::remove_file(from).map_err(|error| DatabaseError::io(IOAction::DeleteFile, from, error))?;
                }
                None => write_by_rename(path, contents)?,
            }
        }

        Ok(())
    }
}

/// `path:line:column` of `offset` of `file`'s contents.
pub(crate) fn position(file: &File, offset: u32) -> String {
    let line = file.line_number(offset);
    let column = offset - file.lines().get(line as usize).copied().unwrap_or_default();

    format!("{}:{}:{}", String::from_utf8_lossy(&file.name), line + 1, column + 1)
}

/// Each error `after` holds that `before` doesn't, by the file and the code of each, on a line of its own that names
/// its place. A moved file's errors stand under its new id, which `renamed` gives the old one of.
fn new_errors(
    server: &Server,
    before: &IssueCollection,
    after: &IssueCollection,
    renamed: &BTreeMap<FileId, FileId>,
) -> Option<String> {
    let file_of = |file: FileId| renamed.get(&file).copied().unwrap_or(file);
    let key = |issue: &Issue| {
        let file = issue.annotations.first().map(|annotation| file_of(annotation.span.file_id));

        (file, issue.code.clone())
    };
    let errors = |issues: &IssueCollection| {
        let mut counts = BTreeMap::new();
        for issue in issues.iter().filter(|issue| issue.level == Level::Error) {
            *counts.entry(key(issue)).or_insert(0_usize) += 1;
        }

        counts
    };
    let held = errors(before);
    let grown = errors(after)
        .into_iter()
        .filter(|(key, count)| held.get(key).copied().unwrap_or_default() < *count)
        .map(|(key, _)| key)
        .collect::<BTreeSet<_>>();
    let lines = after
        .iter()
        .filter(|issue| issue.level == Level::Error && grown.contains(&key(issue)))
        .map(|issue| {
            let place = issue.annotations.first().and_then(|annotation| {
                let file = server.database().get(&annotation.span.file_id).ok()?;

                Some(format!("{}: ", position(&file, file.contents_offset(annotation.span.start.offset, false))))
            });

            format!("{}error: {}", place.unwrap_or_default(), issue.message)
        })
        .collect::<BTreeSet<_>>();

    (!lines.is_empty()).then(|| lines.into_iter().collect::<Vec<_>>().join("\n"))
}
