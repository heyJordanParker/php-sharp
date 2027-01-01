//! The tests of the standard library, as PHP#'s build records them for `sharp show`: a line for each call a `[Test]`
//! method makes of the library, and each class of it the method creates, so no run reads a test's source.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::artifacts::CallTarget;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_database::DatabaseReader;
use mago_database::file::FileType;
use mago_server::Server;
use mago_word::word;

use crate::commands::show::Declaration;
use crate::commands::show::What;
use crate::commands::show::analyzed;
use crate::commands::show::calls;
use crate::commands::show::class_named_at;
use crate::commands::show::dotted;
use crate::commands::show::family;
use crate::commands::show::name_offset;
use crate::commands::show::test_at;
use crate::commands::show::words;
use crate::config::Configuration;
use crate::config::standard_library_folder;
use crate::error::Error;

/// The file of the standard library's folder that holds the calls its tests make. Each line is the class and method
/// called, the method empty for a class a test creates, then the test's name, its namespace, its file and its line,
/// between tabs.
const TESTS_FILE: &str = "tests.tsv";

/// Record what the standard library's tests call, as PHP#'s build does in the library's own project.
#[derive(Parser, Debug)]
#[command(name = "library-tests", about = "Record what the standard library's tests call.", hide = true)]
pub struct LibraryTestsCommand {
    /// The file to write.
    pub file: PathBuf,
}

impl LibraryTestsCommand {
    /// Writes a line for each call a test of the project makes of its `library/`.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project, or of writing the file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let server = analyzed(configuration, color_choice)?;
        let codebase = server.codebase();
        let database = server.database();
        let of_library = |file_id| database.get(&file_id).is_ok_and(|file| file.name.starts_with(b"library/"));
        let classes: Vec<_> = codebase.class_likes.values().filter(|class| of_library(class.span.file_id)).collect();

        let mut lines = BTreeSet::new();
        let tests =
            database.files().filter(|file| file.file_type == FileType::Host && file.name.starts_with(b"tests/"));
        for file in tests {
            let file_name = String::from_utf8_lossy(&file.name);
            let file_name = file_name.rsplit('/').next().unwrap_or_default();
            let mut record = |class: &str, method: &str, offset: u32| {
                if let Some(test) = test_at(&server, file.id, offset) {
                    let (name, namespace, line) = (test.name, test.namespace, test.line);
                    lines.insert(format!("{class}\t{method}\t{name}\t{namespace}\t{file_name}\t{line}\n"));
                }
            };

            for ((start, end), targets) in server.call_targets(file.id) {
                for target in targets {
                    if let CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. } =
                        target
                        && codebase.get_class_like(*class).is_some_and(|class| of_library(class.span.file_id))
                    {
                        let offset = name_offset(file.sharp_source(), start, end);
                        record(&class.to_string(), &method.to_string(), offset);
                    }
                }
            }

            // A `new` records no call, so a creation is a name of the class that follows `new`.
            for class in &classes {
                let written = dotted(class.original_name.as_bytes());
                let short = written.rsplit('.').next().unwrap_or_default();
                if words(file.contents(), short.as_bytes()).next().is_none() {
                    continue;
                }
                for (start, _) in server.name_references(file.id, class.original_name.as_bytes()) {
                    if class_named_at(&server, &file, start).call {
                        record(&class.name.to_string(), "", start);
                    }
                }
            }
        }

        let mut text = String::new();
        for line in lines {
            let _ = write!(text, "{line}");
        }
        std::fs::write(&self.file, text).map_err(|error| Error::Workspace(error.to_string()))?;
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(ExitCode::SUCCESS)
    }
}

/// The standard library's tests that call `declaration`, or create the class it is, each with its name and its place.
/// None when the project's own files declare it.
///
/// # Errors
///
/// Returns the error of reading what the build recorded.
pub(crate) fn of(server: &Server, declaration: &Declaration) -> Result<Vec<(String, String)>, Error> {
    let shipped = server.database().get(&declaration.span.file_id).is_ok_and(|file| file.is_standard_library);
    let Some(folder) = standard_library_folder().filter(|_| shipped) else {
        return Ok(Vec::new());
    };
    let path = folder.join(TESTS_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::Workspace(format!("{}: {error}. Reinstall PHP#.", path.display())))?;

    let codebase = server.codebase();
    let family = family(server, declaration.what);
    let class_key = |name| codebase.get_class_like(name).map(|class| class.name);
    // The class a test creates to reach this declaration: the class it is, or the one whose constructor it is.
    let created = match declaration.what {
        What::Class(name) => class_key(name),
        What::Callee(FunctionLikeIdentifier::Method(class, method))
            if method.as_bytes().eq_ignore_ascii_case(b"__construct") =>
        {
            class_key(class)
        }
        _ => None,
    };

    let mut found: Vec<(String, u32, String)> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        let (Some(class), Some(method), Some(name), Some(namespace), Some(file), Some(at)) =
            (fields.next(), fields.next(), fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let called = if method.is_empty() {
            created.is_some() && class_key(word(class.as_bytes())) == created
        } else if let What::Callee(declared) = declaration.what {
            calls(
                server,
                FunctionLikeIdentifier::Method(word(class.as_bytes()), word(method.as_bytes())),
                declared,
                &family,
            )
        } else {
            false
        };
        if called {
            let at: u32 = at.parse().unwrap_or_default();
            found.push((format!("{namespace}, {file}"), at, name.to_owned()));
        }
    }
    found.sort();
    found.dedup();

    Ok(found.into_iter().map(|(place, at, name)| (name, format!("{place}:{at}"))).collect())
}
