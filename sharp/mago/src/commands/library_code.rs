//! `mago library-code <folder>`: compiles the standard library's trees to the code of the engine this mago holds.
//!
//! The standard library is compiled once, as trees every platform's checker reads, and its code can't be: the op arrays
//! of a file name one engine build's opcodes, classes and strings. So each platform's build runs this command over the
//! package's `.sharp` folder, and the engine of that build loads the code it wrote from beside itself, from the folder
//! named by its build, as `sharp.library_code` says.

use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::read_ref;
use mago_sharp_bridge::unit;

use crate::commands::compile::compile_code;
use crate::commands::outcome::CommandOutcome;
use crate::config::Configuration;
use crate::error::Error;

/// The number of bytes at the start of a file's code that name the build of the engine that compiled it.
const BUILD_HASH_LENGTH: usize = 16;

/// Command that writes the code of the standard library's compiled files for the engine this mago holds.
#[derive(Parser, Debug)]
#[command(name = "library-code")]
pub struct LibraryCodeCommand {
    /// The folder the code goes under, as a folder named by the build of the engine, then a file named by the key of
    /// each compiled file.
    #[arg(value_name = "FOLDER")]
    pub folder: PathBuf,

    /// Writes only the code of the analysis SDK, `Sharp/Analysis`, which only extension hosts load, in place of the rest
    /// of the library.
    #[arg(long)]
    pub analysis: bool,
}

impl LibraryCodeCommand {
    /// Compiles the tree of each compiled file in the newest generation of the workspace's `.sharp` folder to code, and
    /// writes it under `folder`.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the generation, of compiling a tree, or of writing a file.
    pub fn execute(self, configuration: Configuration, _color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        let workspace = configuration.source.workspace.clone();
        let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace, error))?;
        let compiled_folder = root.join(unit::COMPILED_FOLDER);
        let newest = unit::newest_generation(&compiled_folder);
        let Some(tree) = read_ref(&newest) else {
            let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "the newest generation names no tree");

            return Err(DatabaseError::io(IOAction::ReadFile, &newest, missing).into());
        };
        let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
        let written = write_code(&objects, tree, Path::new(""), &self.folder, self.analysis)?;
        println!("Wrote the code of {written} files of the standard library under {}.", self.folder.display());

        Ok(CommandOutcome::from(ExitCode::SUCCESS))
    }
}

/// Writes the code of each compiled file under the tree `tree`, whose path in the library is `path`, under `folder`,
/// and gives how many it wrote.
fn write_code(
    objects: &Objects,
    tree: ObjectId,
    path: &Path,
    folder: &Path,
    analysis: bool,
) -> Result<usize, DatabaseError> {
    let entries =
        objects.read_tree(tree).map_err(|error| DatabaseError::io(IOAction::ReadFile, objects.folder(), error))?;
    let mut written = 0;
    for (name, kind, id) in entries.iter() {
        let path = path.join(String::from_utf8_lossy(name).as_ref());
        match kind {
            Kind::Tree => written += write_code(objects, id, &path, folder, analysis)?,
            Kind::Blob if is_analysis(&path) != analysis => {}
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
                let build = hex(&code[..BUILD_HASH_LENGTH.min(code.len())]);
                let destination = folder.join(build);
                std::fs::create_dir_all(&destination)
                    .map_err(|error| DatabaseError::io(IOAction::WriteFile, &destination, error))?;
                let file = destination.join(hex(&header.key));
                std::fs::write(&file, &code).map_err(|error| DatabaseError::io(IOAction::WriteFile, &file, error))?;
                written += 1;
            }
        }
    }

    Ok(written)
}

/// Whether the compiled file at `path` is part of the analysis SDK.
fn is_analysis(path: &Path) -> bool {
    path.components().collect::<Vec<_>>().windows(2).any(|pair| {
        pair[0].as_os_str() == "Sharp" && pair[1].as_os_str() == "Analysis"
    })
}

/// The lowercase hexadecimal digits of `bytes`.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    bytes.iter().fold(String::new(), |mut digits, byte| {
        let _ = write!(digits, "{byte:02x}");
        digits
    })
}
