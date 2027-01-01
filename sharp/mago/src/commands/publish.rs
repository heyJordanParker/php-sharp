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
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::project::this_platform;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::read_ref;
use mago_sharp_bridge::unit;

use crate::commands::build::BuildCommand;
use crate::commands::compile::AUTOLOAD;
use crate::commands::compile::CLASSES;
use crate::commands::compile::CompileCommand;
use crate::commands::compile::EXPORTS;
use crate::commands::compile::compile_code;
use crate::commands::outcome::CommandOutcome;
use crate::commands::packages;
use crate::config::Configuration;
use crate::container;
use crate::error::Error;

/// The folder of the `.sharp` folder that holds the code of each compiled file, under a folder named by the engine's
/// build, then a file named by the compiled file's key.
pub const LIBRARY_CODE: &str = "library-code";

/// The folder of the `.sharp` folder that holds the code of the analysis SDK, `Sharp/Analysis`, laid out as
/// [`LIBRARY_CODE`] is, since only extension hosts load it.
pub const ANALYSIS_CODE: &str = "analysis-code";

/// The number of bytes at the start of a file's code that name the build of the engine that compiled it.
const BUILD_HASH_LENGTH: usize = 16;

/// Command that compiles the project and keeps only what the runtime reads of the `.sharp` folder.
#[derive(Parser, Debug, Default)]
#[command(name = "publish")]
pub struct PublishCommand {
    /// Builds a container image of the project, with no Dockerfile and no Docker, and loads it into Docker or Podman.
    #[arg(long)]
    pub container: bool,

    /// Pushes the image to this registry, as `ghcr.io/acme`, in place of loading it.
    #[arg(long, requires = "container")]
    pub registry: Option<String>,

    /// Tags the image, as `1.4.0`. Repeat it for several tags.
    #[arg(long = "tag", requires = "container")]
    pub tags: Vec<String>,

    /// Builds the image for these platforms, as `linux/amd64,linux/arm64`.
    #[arg(long = "platform", requires = "container")]
    pub platforms: Vec<String>,

    /// Writes the image to this file as an OCI archive.
    #[arg(long, requires = "container")]
    pub archive: Option<PathBuf>,
}

impl PublishCommand {
    /// Compiles as [`CompileCommand::execute`] does, with the same output. When a file is refused, it deletes nothing
    /// and returns the compile's outcome. With `--container` it leaves the `.sharp` folder as the compile wrote it, so
    /// a second publish of an unchanged project compiles nothing, and publishes a copy of it into the image. Otherwise
    /// it deletes every file of the `.sharp` folder the runtime never
    /// reads, every generation but the newest, and every object of the folder's store that generation doesn't reach,
    /// then writes the code of each compiled file of the newest generation under [`LIBRARY_CODE`].
    ///
    /// # Errors
    ///
    /// Returns the error of the compile, of reading or deleting a file of the `.sharp` folder, of compiling a tree to
    /// code, or of writing a file.
    pub fn execute(self, mut configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        configuration.publishing = true;
        let workspace = configuration.source.workspace.clone();
        #[cfg(feature = "native")]
        if !self.container && crate::commands::native::is_native_project(&workspace) {
            let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace, error))?;
            let mut outcome = BuildCommand { writes_executable: true, ..BuildCommand::default() }
                .execute(configuration, color_choice)?;
            if outcome.exit_code == ExitCode::SUCCESS
                && let Err(message) = packages::leave_out_features(&root, this_platform())
            {
                eprintln!("error: {message}");
                outcome.exit_code = ExitCode::FAILURE;
            }

            return Ok(outcome);
        }
        // The engine draws no page that runs in the browser, so such an app ships as its own program.
        #[cfg(feature = "native")]
        let program = crate::commands::native::has_pages(&workspace)
            .then(|| crate::commands::native::project_executable(&workspace));
        #[cfg(not(feature = "native"))]
        let program: Option<PathBuf> = None;
        let mut outcome = if program.is_some() {
            BuildCommand { writes_executable: true, ..BuildCommand::default() }.execute(configuration, color_choice)?
        } else {
            CompileCommand::default().execute(configuration, color_choice)?
        };
        if outcome.exit_code != std::process::ExitCode::SUCCESS {
            return Ok(outcome);
        }
        let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.clone(), error))?;
        let compiled_folder = root.join(unit::COMPILED_FOLDER);
        // A project with no PHP# file compiles nothing, so the compile writes no `.sharp` folder.
        let compiled = program.is_none() && compiled_folder.join(AUTOLOAD).is_file();
        if !self.container {
            if compiled {
                publish_folder(&compiled_folder)?;
            }
            // After the compile, which reads the test files and what they use.
            if let Err(message) = packages::leave_out_features(&root, this_platform()) {
                eprintln!("error: {message}");
                outcome.exit_code = ExitCode::FAILURE;
            }

            return Ok(outcome);
        }
        let staging = tempfile::tempdir().map_err(|error| DatabaseError::io(IOAction::WriteFile, &root, error))?;
        let published = staging.path().join(unit::COMPILED_FOLDER);
        std::fs::create_dir_all(&published)
            .map_err(|error| DatabaseError::io(IOAction::WriteFile, &published, error))?;
        if compiled {
            for name in [AUTOLOAD, CLASSES, EXPORTS, unit::GENERATIONS, sharp::OBJECTS] {
                copy(&compiled_folder.join(name), &published.join(name))?;
            }
            publish_folder(&published)?;
        }
        let options = container::Options {
            registry: self.registry,
            tags: self.tags,
            platforms: self.platforms,
            archive: self.archive,
            program: program
                .and_then(|program| Some(program.strip_prefix(&workspace).ok()?.to_string_lossy().into_owned())),
        };
        // Each image takes vendor/ without what only a feature lists, which the project gets back whether or not the
        // image was built.
        let built =
            container::publish(&root, &published, &options, |platform| packages::leave_out_features(&root, platform));
        let brought_back = packages::bring_back_features(&root);
        match built {
            Ok(lines) => lines.iter().for_each(|line| println!("{line}")),
            Err(message) => {
                eprintln!("error: {message}");
                outcome.exit_code = ExitCode::FAILURE;
            }
        }
        if let Err(message) = brought_back {
            eprintln!("error: {message}");
            outcome.exit_code = ExitCode::FAILURE;
        }

        Ok(outcome)
    }
}

/// Keeps in the `.sharp` folder `compiled_folder` only what the runtime reads, and writes the code of its compiled files.
///
/// # Errors
///
/// Returns the error of reading or deleting a file of the folder, of compiling a tree to code, or of writing a file.
fn publish_folder(compiled_folder: &Path) -> Result<(), Error> {
    let tree = keep_what_the_runtime_reads(compiled_folder)?;
    let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
    write_code(&objects, tree, Path::new(""), compiled_folder)?;

    Ok(())
}

/// Copies the file or folder `source` to `destination`.
///
/// # Errors
///
/// Returns the error of reading `source` or of writing `destination`.
fn copy(source: &Path, destination: &Path) -> Result<(), DatabaseError> {
    let copied = |error| DatabaseError::io(IOAction::WriteFile, destination, error);
    if !source.is_dir() {
        let parent = destination.parent().unwrap_or(destination);
        std::fs::create_dir_all(parent).map_err(copied)?;

        return std::fs::copy(source, destination).map(|_| ()).map_err(copied);
    }
    std::fs::create_dir_all(destination).map_err(copied)?;
    for entry in std::fs::read_dir(source).map_err(|error| DatabaseError::io(IOAction::OpenFolder, source, error))? {
        let name = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, source, error))?.file_name();
        copy(&source.join(&name), &destination.join(&name))?;
    }

    Ok(())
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

/// Writes the code of each compiled file under the tree `tree`, whose path in the project is `path`, under
/// [`ANALYSIS_CODE`] of `compiled_folder` for the analysis SDK's files, and under [`LIBRARY_CODE`] for every other.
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
                let folder = compiled_folder.join(if is_analysis(&path) { ANALYSIS_CODE } else { LIBRARY_CODE });
                let destination = folder.join(hex(&code[..BUILD_HASH_LENGTH.min(code.len())]));
                std::fs::create_dir_all(&destination)
                    .map_err(|error| DatabaseError::io(IOAction::WriteFile, &destination, error))?;
                let file = destination.join(hex(&header.key));
                std::fs::write(&file, &code).map_err(|error| DatabaseError::io(IOAction::WriteFile, &file, error))?;
            }
        }
    }

    Ok(())
}

/// Whether the compiled file at `path` is part of the analysis SDK.
fn is_analysis(path: &Path) -> bool {
    path.components()
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| pair[0].as_os_str() == "Sharp" && pair[1].as_os_str() == "Analysis")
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
