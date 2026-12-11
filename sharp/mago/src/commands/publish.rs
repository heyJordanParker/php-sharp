//! `mago publish`: compiles the project as `mago compile` does, then, when every file is accepted, keeps in the
//! `.sharp` folder only what the runtime reads, so a Dockerfile's build stage copies a folder with no build store.
//!
//! The runtime reads the folder's `autoload.php`, `classes.php` and `exports.php`, its newest generation and the
//! objects that generation reaches. The record of the compile, the analysis and its store, the proofs, the locks and
//! every older generation are what the next compile reads, so the command deletes them: the project is built once.

use std::path::Path;

use clap::ColorChoice;
use clap::Parser;

use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_objects::Objects;
use mago_objects::read_ref;
use mago_sharp_bridge::unit;

use crate::commands::compile::AUTOLOAD;
use crate::commands::compile::CLASSES;
use crate::commands::compile::CompileCommand;
use crate::commands::compile::EXPORTS;
use crate::commands::outcome::CommandOutcome;
use crate::config::Configuration;
use crate::error::Error;

/// Command that compiles the project and keeps only what the runtime reads of the `.sharp` folder.
#[derive(Parser, Debug, Default)]
#[command(name = "publish")]
pub struct PublishCommand {}

impl PublishCommand {
    /// Compiles as [`CompileCommand::execute`] does, with the same output. When a file is refused, it deletes nothing
    /// and returns the compile's outcome. Otherwise it deletes every file of the `.sharp` folder the runtime never
    /// reads, every generation but the newest, and every object of the folder's store that generation doesn't reach.
    ///
    /// # Errors
    ///
    /// Returns the error of the compile, or of reading or deleting a file of the `.sharp` folder.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        let workspace = configuration.source.workspace.clone();
        let outcome = CompileCommand::default().execute(configuration, color_choice)?;
        if outcome.exit_code != std::process::ExitCode::SUCCESS {
            return Ok(outcome);
        }
        let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace, error))?;
        keep_what_the_runtime_reads(&root.join(unit::COMPILED_FOLDER))?;

        Ok(outcome)
    }
}

/// Deletes from the `.sharp` folder `compiled_folder` everything but [`AUTOLOAD`], [`CLASSES`], [`EXPORTS`], the newest
/// generation's ref and the folder's store, which keeps only the objects that generation reaches in one pack.
///
/// # Errors
///
/// Returns the error of reading a ref, or of listing or deleting a file or a folder.
fn keep_what_the_runtime_reads(compiled_folder: &Path) -> Result<(), DatabaseError> {
    let newest = unit::newest_generation(compiled_folder);
    let Some(root) = read_ref(&newest) else {
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "the newest generation names no tree");

        return Err(DatabaseError::io(IOAction::ReadFile, &newest, missing));
    };
    delete_all_but(compiled_folder, &[AUTOLOAD, CLASSES, EXPORTS, unit::GENERATIONS, sharp::OBJECTS])?;
    let generations = compiled_folder.join(unit::GENERATIONS);
    delete_all_but(&generations, &[newest.file_name().and_then(|name| name.to_str()).unwrap_or_default()])?;
    let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
    objects.keep_only(&[root]).map_err(|error| DatabaseError::io(IOAction::DeleteFile, objects.folder(), error))
}

/// Deletes each entry of the folder `folder` whose name isn't in `kept`.
///
/// # Errors
///
/// Returns the error of listing the folder, or of deleting an entry.
fn delete_all_but(folder: &Path, kept: &[&str]) -> Result<(), DatabaseError> {
    let entries = std::fs::read_dir(folder).map_err(|error| DatabaseError::io(IOAction::OpenFolder, folder, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, folder, error))?;
        if entry.file_name().to_str().is_some_and(|name| kept.contains(&name)) {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| DatabaseError::io(IOAction::WalkFolder, folder, error))?;
        let deleted = if kind.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        deleted.map_err(|error| DatabaseError::io(IOAction::DeleteFile, &path, error))?;
    }

    Ok(())
}
