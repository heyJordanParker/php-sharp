//! `mago publish`: compiles the project as `mago compile` does, then, when every file is accepted, keeps in the
//! `.sharp` folder only what the runtime reads, so a Dockerfile's build stage copies a folder with no build store, and
//! writes the code of each compiled file for the engine this binary holds.
//!
//! The runtime reads the folder's `autoload.php`, `classes.php` and `exports.php`, its newest generation and the
//! objects that generation reaches. The record of the compile, the analysis and its store, the proofs, the locks and
//! every older generation are what the next compile reads, so the command deletes them: the project is built once.
//!
//! The trees serve every platform, and their code can't: the op arrays of a file name one engine build's opcodes,
//! classes and strings. So the code goes under [`LIBRARY_CODE`], in a folder named by the engine's build, and the engine
//! of that build loads it from there, as `sharp.library_code` says.

use std::path::Path;

use clap::ColorChoice;
use clap::Parser;

use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::read_ref;
use mago_sharp_bridge::unit;

use crate::commands::compile::AUTOLOAD;
use crate::commands::compile::CLASSES;
use crate::commands::compile::CompileCommand;
use crate::commands::compile::EXPORTS;
use crate::commands::compile::compile_code;
use crate::commands::outcome::CommandOutcome;
use crate::config::Configuration;
use crate::error::Error;

/// The folder of the `.sharp` folder that holds the code of each compiled file, under a folder named by the engine's
/// build, then a file named by the compiled file's key.
pub const LIBRARY_CODE: &str = "library-code";

/// The folder of the `.sharp` folder that holds the code of each compiled file of the analysis SDK, `Sharp.Analysis`,
/// laid out as [`LIBRARY_CODE`] is, since only an extension host's engine loads it.
pub const ANALYSIS_CODE: &str = "analysis-code";

/// The number of bytes at the start of a file's code that name the build of the engine that compiled it.
const BUILD_HASH_LENGTH: usize = 16;

/// Command that compiles the project and keeps only what the runtime reads of the `.sharp` folder.
#[derive(Parser, Debug, Default)]
#[command(name = "publish")]
pub struct PublishCommand {}

impl PublishCommand {
    /// Compiles as [`CompileCommand::execute`] does, with the same output. When a file is refused, it deletes nothing
    /// and returns the compile's outcome. Otherwise it deletes every file of the `.sharp` folder the runtime never
    /// reads, every generation but the newest, and every object of the folder's store that generation doesn't reach,
    /// then writes the code of each compiled file of the newest generation under [`LIBRARY_CODE`].
    ///
    /// # Errors
    ///
    /// Returns the error of the compile, of reading or deleting a file of the `.sharp` folder, of compiling a tree to
    /// code, or of writing a file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        let workspace = configuration.source.workspace.clone();
        let outcome = CompileCommand::default().execute(configuration, color_choice)?;
        if outcome.exit_code != std::process::ExitCode::SUCCESS {
            return Ok(outcome);
        }
        let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace, error))?;
        let compiled_folder = root.join(unit::COMPILED_FOLDER);
        let tree = keep_what_the_runtime_reads(&compiled_folder)?;
        let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
        write_code(&objects, tree, Path::new(""), &compiled_folder)?;

        Ok(outcome)
    }
}

/// Deletes from the `.sharp` folder `compiled_folder` everything but [`AUTOLOAD`], [`CLASSES`], [`EXPORTS`], the newest
/// generation's ref and the folder's store, which keeps only the objects that generation reaches in one pack, and gives
/// the tree that generation names.
///
/// # Errors
///
/// Returns the error of reading a ref, or of listing or deleting a file or a folder.
fn keep_what_the_runtime_reads(compiled_folder: &Path) -> Result<ObjectId, DatabaseError> {
    let newest = unit::newest_generation(compiled_folder);
    let Some(root) = read_ref(&newest) else {
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "the newest generation names no tree");

        return Err(DatabaseError::io(IOAction::ReadFile, &newest, missing));
    };
    delete_all_but(compiled_folder, &[AUTOLOAD, CLASSES, EXPORTS, unit::GENERATIONS, sharp::OBJECTS])?;
    let generations = compiled_folder.join(unit::GENERATIONS);
    delete_all_but(&generations, &[newest.file_name().and_then(|name| name.to_str()).unwrap_or_default()])?;
    let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
    objects.keep_only(&[root]).map_err(|error| DatabaseError::io(IOAction::DeleteFile, objects.folder(), error))?;

    Ok(root)
}

/// Writes the code of each compiled file under the tree `tree`, whose path in the project is `path`, under the `.sharp`
/// folder `compiled_folder`'s [`ANALYSIS_CODE`] for a file of the analysis SDK, and its [`LIBRARY_CODE`] for the rest.
///
/// # Errors
///
/// Returns the error of reading an object, of compiling a tree to code, or of writing a file.
fn write_code(objects: &Objects, tree: ObjectId, path: &Path, compiled_folder: &Path) -> Result<(), DatabaseError> {
    let entries =
        objects.read_tree(tree).map_err(|error| DatabaseError::io(IOAction::ReadFile, objects.folder(), error))?;
    for (name, kind, id) in entries.iter() {
        let path = path.join(String::from_utf8_lossy(name).as_ref());
        match kind {
            Kind::Tree => write_code(objects, id, &path, compiled_folder)?,
            Kind::Blob => {
                let bytes =
                    objects.read_blob(id).map_err(|error| DatabaseError::io(IOAction::ReadFile, &path, error))?;
                let Some(source) = unit::tree(&bytes) else {
                    continue;
                };
                let Ok(header) = unit::header(&bytes) else {
                    continue;
                };
                let placeholder = path.to_string_lossy().trim_end_matches('c').to_owned();
                let code = compile_code(&path, source, placeholder.as_bytes())?;
                let folder = if is_analysis(&path) { ANALYSIS_CODE } else { LIBRARY_CODE };
                let destination = compiled_folder.join(folder).join(hex(&code[..BUILD_HASH_LENGTH.min(code.len())]));
                std::fs::create_dir_all(&destination)
                    .map_err(|error| DatabaseError::io(IOAction::WriteFile, &destination, error))?;
                let file = destination.join(hex(&header.key));
                std::fs::write(&file, &code).map_err(|error| DatabaseError::io(IOAction::WriteFile, &file, error))?;
            }
        }
    }

    Ok(())
}

/// Whether `path` is a file of the analysis SDK: under a `Sharp/Analysis` folder.
fn is_analysis(path: &Path) -> bool {
    let parts: Vec<_> = path.components().map(|part| part.as_os_str()).collect();

    parts.windows(2).any(|pair| pair[0] == "Sharp" && pair[1] == "Analysis")
}

/// The lowercase hexadecimal digits of `bytes`.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    bytes.iter().fold(String::new(), |mut digits, byte| {
        let _ = write!(digits, "{byte:02x}");
        digits
    })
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
