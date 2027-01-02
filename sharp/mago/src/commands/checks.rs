//! The checks of a project: the analyzers in its `checks/` folder, which run on every build.
//!
//! The folder is a unit of its own. Its classes compile with the standard library alone into one library, which the
//! build loads into this process and runs on the analysis of the app, so a check never runs a line of the app. The
//! library is kept by the hash of its sources, and a build whose checks did not change loads the one it kept.

mod library;
mod project;
mod types;

use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;
use std::path::PathBuf;

use clap::ColorChoice;
use mago_database::DatabaseReader;
use mago_extension::discovery;
use mago_extension::discovery::ClassFact;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_server::Server;
use mago_sharp_bridge::unit;
use mago_span::Position;
use mago_span::Span;
use mago_text_edit::TextEdit;

use self::library::Loaded;
use self::library::Value;
use self::project::Arguments;
use self::project::FUNCTIONS;
use self::project::Project;
use crate::commands::compile::library_checker;
use crate::commands::compile::project_server;
use crate::commands::program::Refusal;
use crate::commands::program::Request;
use crate::commands::program::lower;
use crate::commands::restore::Install;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;

/// The file of the class whose `main` method runs every analyzer of the project.
const ENTRY: &str = "checks/SharpRunChecks.sharp";

/// What an analyzer reported, as the program that ran it wrote it.
#[derive(Debug, serde::Deserialize)]
struct Finding {
    level: String,
    message: String,
    file: String,
    start: u32,
    end: u32,
    #[serde(default)]
    fixes: Vec<Fix>,
}

#[derive(Debug, serde::Deserialize)]
struct Fix {
    edits: Vec<Edit>,
}

#[derive(Debug, serde::Deserialize)]
struct Edit {
    start: u32,
    end: u32,
    text: String,
}

/// The issues the project's checks report on the analysis `server` holds, each with the edits of its fixes. A project
/// with no `checks/` folder reports none.
///
/// # Errors
///
/// Returns the error of compiling the checks, or the refusal that says why they can't run.
pub(crate) fn issues(
    configuration: &Configuration,
    color_choice: ColorChoice,
    server: &Server,
) -> Result<Result<Vec<Issue>, Refusal>, Error> {
    let folder = configuration.source.workspace.join(discovery::CHECKS_FOLDER);
    if !folder.is_dir() {
        return Ok(Ok(Vec::new()));
    }
    let install = match Install::find() {
        Ok(install) => install,
        Err(message) => return Ok(Err(Refusal::message(&message))),
    };
    let (runtime, system) = install.native(false);
    let folders: Vec<String> = configuration
        .source
        .paths
        .iter()
        .filter(|path| path.as_str() != discovery::CHECKS_FOLDER)
        .map(|path| format!("{}/", path.trim_end_matches('/')))
        .collect();
    let project = Project::of(server.codebase(), server.database(), &folders);
    let stored = match stored_library(configuration, &folder, &runtime, &project) {
        Ok(stored) => stored,
        Err(message) => return Ok(Err(Refusal::message(&message))),
    };
    if !stored.is_file()
        && let Err(refusal) = compile(configuration, color_choice, &runtime, &system, &stored)?
    {
        return Ok(Err(refusal));
    }

    Ok(ran(server, &stored, project))
}

/// Where the library of these checks is kept: named by the hash of what it is made of, so each change of a check, of
/// the standard library, of this `sharp` or of the runtime makes a new one.
fn stored_library(
    configuration: &Configuration,
    folder: &Path,
    runtime: &Path,
    project: &Project<'_>,
) -> Result<PathBuf, String> {
    let mut made_of = library_checker().to_vec();
    for path in [std::env::current_exe().map_err(|error| error.to_string())?, runtime.to_path_buf()] {
        let metadata =
            std::fs::metadata(&path).map_err(|error| format!("{} can't be read: {error}.", path.display()))?;
        made_of.extend(metadata.len().to_le_bytes());
        made_of.extend(format!("{:?}", metadata.modified().ok()).bytes());
    }
    let mut files = Vec::new();
    sources_of(folder, folder, &mut files).map_err(|error| format!("{} can't be read: {error}.", folder.display()))?;
    files.sort();
    for (name, bytes) in files {
        made_of.extend(name.as_bytes());
        made_of.push(0);
        made_of.extend(unit::source_hash(&bytes));
    }
    // A check names the app's declarations, so each rename of one makes the library again, and its analysis refuses the
    // check that forgot it.
    made_of.extend(project.declarations());
    let key: String = unit::source_hash(&made_of).iter().map(|byte| format!("{byte:02x}")).collect();
    let cache = mago_sharp_lean::cache_root(&configuration.environment).map_err(|error| error.to_string())?;

    Ok(cache.join("checks").join(key))
}

/// Each PHP# file under `folder`, by its path from `root`, with its bytes.
fn sources_of(root: &Path, folder: &Path, found: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            sources_of(root, &path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "sharp") {
            let name = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().into_owned();
            found.push((name, std::fs::read(&path)?));
        }
    }

    Ok(())
}

/// Compiles the checks of the project into `library`.
fn compile(
    configuration: &Configuration,
    color_choice: ColorChoice,
    runtime: &Path,
    system: &Path,
    library: &Path,
) -> Result<Result<(), Refusal>, Error> {
    let mut unit = configuration.clone();
    // The app is analyzed beside the checks, so a check names its classes with `typeof` and `nameof`, and a use that
    // would run one is the error `check-runs-the-app`. Only the checks' folder is lowered to the program.
    unit.source.paths.retain(|path| path != discovery::CHECKS_FOLDER);
    unit.source.paths.insert(0, discovery::CHECKS_FOLDER.to_owned());
    unit.test_paths.clear();
    let orchestrator = create_orchestrator(&unit, color_choice, false, false);
    let mut server = project_server(&unit, &orchestrator)?;
    let analysis = server.analyze()?;
    let own = |issue: &Issue| {
        issue.primary_span().is_some_and(|span| {
            server.database().get_ref(&span.file_id).is_ok_and(|file| file.name.starts_with(b"checks/"))
        })
    };
    let refused: IssueCollection = analysis.issues.into_iter().filter(|issue| own(issue)).collect();
    if refused.iter().any(|issue| issue.level >= Level::Error) {
        return Ok(Err(Refusal::Issues(refused)));
    }
    let analyzers = analyzers(&server);
    server.database_mut().add(mago_database::file::File::ephemeral(
        ENTRY.as_bytes().to_vec().into(),
        entry(&analyzers).into_bytes().into(),
    ));
    let request = Request { tests: false, folder: b"checks/", program: Some(ENTRY), records: None };
    let lowered = match lower(&mut server, &request)? {
        Ok(lowered) => lowered,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let held = library.with_extension(format!("{}.part", std::process::id()));
    let folder = library.parent().unwrap_or(Path::new("."));
    let written = std::fs::create_dir_all(folder)
        .map_err(|error| format!("{} can't be made: {error}.", folder.display()))
        .and_then(|()| {
            let object = held.with_extension("o");
            let written = mago_native::llvm::write_library_object(&lowered.program, runtime, &object, 3);
            let linked = written.and_then(|_| mago_native::link::link_library(&object, runtime, system, &held));
            let _ = std::fs::remove_file(&object);

            linked
        })
        .and_then(|()| {
            std::fs::rename(&held, library).map_err(|error| format!("{} can't be kept: {error}.", library.display()))
        });
    server.leak();

    Ok(written.map_err(|message| Refusal::message(&message)))
}

/// The full names of the analyzers the project's `checks/` folder declares.
fn analyzers(server: &Server) -> Vec<String> {
    let codebase = server.codebase();
    let database = server.database();
    let facts: Vec<(String, String, Vec<String>, bool)> = codebase
        .class_likes
        .values()
        .filter_map(|class| {
            let file = database.get(&class.span.file_id).ok()?;
            let name = String::from_utf8_lossy(&file.name).into_owned();
            if !name.starts_with(discovery::CHECKS_FOLDER) {
                return None;
            }
            let ancestors =
                class.all_parent_classes.iter().map(|parent| parent.as_str_lossy().replace('\\', ".")).collect();
            let full = class.original_name.as_str_lossy().replace('\\', ".");

            Some((full, name, ancestors, class.flags.is_abstract()))
        })
        .collect();
    let held: Vec<(&str, &str, Vec<&str>, bool)> = facts
        .iter()
        .map(|(name, file, ancestors, is_abstract)| {
            (name.as_str(), file.as_str(), ancestors.iter().map(String::as_str).collect(), *is_abstract)
        })
        .collect();
    let classes = held.iter().map(|(name, file, ancestors, is_abstract)| ClassFact {
        name,
        file,
        ancestors,
        is_abstract: *is_abstract,
    });

    discovery::analyzers(classes).into_iter().map(str::to_owned).collect()
}

/// The source of the class that runs each analyzer and writes what they report.
fn entry(analyzers: &[String]) -> String {
    let imports: String =
        analyzers.iter().enumerate().map(|(at, name)| format!("import {name} as Check{at};\n")).collect();
    let runs: String = (0..analyzers.len()).map(|at| format!("        new Check{at}().analyze(context);\n")).collect();

    format!(
        "namespace SharpChecks;\n\nimport Sharp.Analysis.AnalysisContext;\nimport Sharp.Analysis.ChecksReport;\n{imports}\npublic class SharpRunChecks\n{{\n    public void main()\n    {{\n        const context = new AnalysisContext();\n{runs}        ChecksReport.write(context.diagnostics());\n    }}\n}}\n"
    )
}

thread_local! {
    /// The app the running checks read, for as long as they run.
    static READING: Cell<*const Project<'static>> = const { Cell::new(std::ptr::null()) };
    /// The bytes of the last text a function gave the program, which the program copies before it calls again.
    static HELD: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What the program calls for each function of [`FUNCTIONS`], by the number its context holds.
unsafe extern "C" fn call(context: *const c_void, arguments: *const Value, count: usize, result: *mut Value) {
    let project = READING.get();
    // SAFETY: the function that runs the checks holds the project until they end, on this thread.
    let (project, arguments) =
        unsafe { (&*project, if count == 0 { &[][..] } else { std::slice::from_raw_parts(arguments, count) }) };
    let output = (FUNCTIONS[context as usize].1)(project, &Arguments(arguments));
    // SAFETY: `result` is the one value the program gave for the answer.
    unsafe { *result = HELD.with_borrow_mut(|held| output.value(held)) };
}

/// Runs the library at `stored` on `server`'s analysis, and gives what the checks reported as issues.
fn ran(server: &Server, stored: &Path, project: Project<'_>) -> Result<Vec<Issue>, Refusal> {
    let loaded = Loaded::open(stored).map_err(|message| Refusal::message(&message))?;
    for (at, (name, _)) in FUNCTIONS.iter().enumerate() {
        loaded.declare(name, call, at as *const c_void);
    }
    READING.set(std::ptr::from_ref(&project).cast());
    let code = loaded.run();
    READING.set(std::ptr::null());
    if code != 0 {
        return Err(Refusal::message(&format!("The checks ended with the code {code}.")));
    }
    let report = project.report();
    let findings: Vec<Finding> = serde_json::from_slice(&report)
        .map_err(|error| Refusal::message(&format!("The checks wrote a report that can't be read: {error}.")))?;

    Ok(findings.into_iter().filter_map(|finding| issue_of(server, finding)).collect())
}

/// The issue of a finding, or none when the file it names is not in the analysis.
fn issue_of(server: &Server, finding: Finding) -> Option<Issue> {
    let file = server.database().get_id(finding.file.as_bytes())?;
    let level = if finding.level == "error" { Level::Error } else { Level::Warning };
    let mut issue = Issue::new(level, finding.message).with_code("check").with_annotation(Annotation::primary(
        Span::new(file, Position::new(finding.start), Position::new(finding.end)),
    ));
    for fix in finding.fixes {
        for edit in fix.edits {
            issue = issue
                .with_edit(file, TextEdit::replace(mago_text_edit::TextRange::new(edit.start, edit.end), edit.text));
        }
    }

    Some(issue)
}
