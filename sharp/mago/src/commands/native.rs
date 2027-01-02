//! `sharp debug native`, which compiles a project's classes under `app/` to a native executable. Only a build with the `native`
//! feature holds it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::UNIX_EPOCH;

use clap::ColorChoice;
use clap::Parser;

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_database::markup::Side;
use mago_database::markup::runs_in_browser;
use mago_database::project::this_platform;
use mago_database::script::Scripts;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_native::front;
use mago_native::link::Library;
use mago_native::link::System;
use mago_native::llvm::Level;
use mago_native::llvm::Pages;
use mago_reporting::IssueCollection;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::unit;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Node;
use mago_syntax::cst::Property;
use mago_syntax::parser::parse_file;
use sha2::Digest;
use sha2::Sha256;

use crate::commands::compile::restored_server;
use crate::commands::packages::project_name;
use crate::commands::restore::Install;
use crate::commands::script::Packed;
use crate::commands::script::declare;
use crate::commands::script::pack;
use crate::commands::script::scripts;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;
use mago_server::Server;

/// How many sets of type arguments a program may use before its generics are taken to grow without end.
const SPECIALIZATIONS: usize = 10_000;

#[derive(Parser, Debug)]
pub struct NativeCommand {
    /// The executable to write.
    pub executable: PathBuf,

    /// sharp/runtime's static library, or for a web project sharp/runtime/web's.
    #[arg(long, value_name = "ARCHIVE")]
    pub runtime: PathBuf,

    /// The macOS SDK, or the folder of musl's `libc.a` and start files.
    #[arg(long, value_name = "FOLDER")]
    pub system: PathBuf,

    /// The class whose `value(line, value)` calls write the value, for `sharp/bin/spec`.
    #[arg(long, value_name = "CLASS")]
    pub records: Option<String>,

    /// The file whose class's `main` method the program runs in place of app/Commands.sharp, for `sharp/bin/spec`.
    #[arg(long, value_name = "FILE")]
    pub program: Option<String>,

    /// Writes the program that runs the project's tests, as `sharp test` reads it.
    #[arg(long)]
    pub tests: bool,

    /// Writes the program of the extension host whose file this is, which takes the host's name and file.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["program", "tests"])]
    pub host: Option<String>,

    /// Writes the WebAssembly module of the project's pages, from sharp/runtime/browser's bitcode as
    /// `--runtime` and the archive of its compiler's own functions as `--system`.
    #[arg(long, conflicts_with_all = ["program", "tests", "host"])]
    pub pages: bool,

    /// The file that says what the last program was compiled from, so the same program is not compiled again.
    #[arg(skip)]
    pub(crate) kept: Option<PathBuf>,
}

impl NativeCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        self.execute_from(None, configuration, color_choice)
    }

    /// Compiles from `server`, the analysis the build that just ran holds, or else from the one the last build left.
    pub(crate) fn execute_from(
        mut self,
        server: Option<Server>,
        mut configuration: Configuration,
        color_choice: ColorChoice,
    ) -> Result<ExitCode, Error> {
        // The tests are sources of the test program alone, as they are of `sharp test` alone.
        if self.tests {
            configuration.quick = true;
            let tests = std::mem::take(&mut configuration.test_paths);
            configuration.source.paths.extend(tests);
        }
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        // The analysis the last build of the project left is the one this compile starts from, as `sharp build` does.
        let mut server = match server {
            Some(server) => server,
            None => restored_server(&configuration, &orchestrator, None)?.0,
        };
        let workspace = configuration.source.workspace.clone();
        let scripts = match scripts(&workspace) {
            Ok(scripts) => scripts,
            Err(message) => return Ok(refuse(&message)),
        };
        let found = match declare(&workspace, server.database_mut(), &scripts) {
            Ok(found) => found,
            Err(error) => return Ok(refuse(&error.to_string())),
        };
        // A page's program holds the files its view reaches, and any other all of the app's.
        let mut reached = None;
        let (mut pages, mut shown) = (Vec::new(), BTreeMap::new());
        if self.pages {
            shown = server.database().page_views_of_each();
            match compile_pages(server.database_mut(), &scripts) {
                Ok((files, names)) => (reached, pages) = (Some(files), names),
                Err(message) => return Ok(refuse(&message)),
            }
            self.program = Some(PAGE_PROGRAM.to_owned());
        } else {
            server.database_mut().draw_pages(Side::Server, &scripts);
        }
        let tests = self.tests;
        // A program that stands outside `app/` is one `sharp` wrote for a command of its own.
        let program = self.program.clone().map(String::into_bytes);
        let is_compiled = |file: &File| match &reached {
            Some(reached) => reached.contains(file.name.as_ref()),
            None => is_compiled(file, tests) || program.as_deref() == Some(file.name.as_ref()),
        };
        compile_library(server.database_mut(), &is_compiled, tests, self.host.is_some(), self.pages);
        let database = server.database();
        // A page's program is written from the files it holds alone, so an edit of the server's code leaves it as it is.
        let inputs = |file: &File| !self.pages || is_compiled(file) || file.is_standard_library;
        let key = match &self.kept {
            Some(_) => {
                let settings = serde_json::to_vec(&(&configuration.server, configuration.quick))?;

                Some(self.inputs(database, &inputs, &pages, &settings))
            }
            None => None,
        };
        let packed = Packed { found: found.as_ref(), pages: &pages, shown: &shown };
        if let (Some(kept), Some(key)) = (&self.kept, &key) {
            if self.pages
                && let Some(written) = kept_pages(kept, key)
            {
                let packed = pack(&workspace, &workspace.join(PAGE_FILES), &written, &packed);
                server.leak();

                return Ok(packed.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS));
            }
            if !self.pages && std::fs::read_to_string(kept).is_ok_and(|held| held == of_written(key, &self.executable))
            {
                server.leak();

                return Ok(ExitCode::SUCCESS);
            }
        }
        // A host's file declares the classes its program runs, so they compile ahead though no PHP# code names them,
        // with each method and property hook the file's statements may run by name.
        let mut hosted = Vec::new();
        if let Some(host) = &self.host {
            let Some(file) = database.files().find(|file| file.name.as_ref() == host.as_bytes()) else {
                return Ok(refuse(&format!("{host} is no file of the project's `app/`.")));
            };
            hosted = hosted_calls(&file);
            let entry = database.files().find(|file| file.is_standard_library && file.name.ends_with(HOST_PROGRAM));
            self.program = entry.map(|file| String::from_utf8_lossy(&file.name).into_owned());
        }
        // Only a musl program links these libraries yet, so elsewhere their functions are as PHP's without them.
        let libraries: Vec<Library> = Library::ALL
            .into_iter()
            .filter(|library| cfg!(target_os = "linux") && names_one_of(database, library.functions()))
            .collect();
        // The packages the project installs, which the PHP compiler writes for each class the program names.
        let packages: Vec<(String, Vec<u8>)> = database
            .files()
            .filter(|file| {
                file.name.ends_with(b".php") && (file.file_type == FileType::Vendored || file.name.starts_with(b"app/"))
            })
            .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file.contents().to_vec()))
            .collect();
        server.analyze_changed()?;
        let sources = |file: &File| is_compiled(file) || file.is_standard_library && file.file_type == FileType::Host;
        let mut declared = Vec::new();
        let mut bindings = Vec::new();
        let effects = server.effects();
        let declare = |checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata| {
            let classes = front::declare(checked, codebase, self.tests, effects)?;

            Ok::<_, front::Unsupported>((classes, front::bindings(checked, codebase, self.tests)?))
        };
        for file in server.checked_programs(sources, declare)? {
            match file {
                Ok(Ok((classes, bound))) => {
                    declared.extend(classes);
                    bindings.extend(bound);
                }
                Ok(Err(unsupported)) => return Ok(refuse(&unsupported.to_string())),
                Err(issues) => return Ok(refuse_all(&issues)),
            }
        }
        // A class of plain PHP that a class of the program extends gives its fields first to the objects of each below.
        let mut plain = mago_hash::HashMap::default();
        let parents = front::plain_bases(&declared);
        if !parents.is_empty() {
            let sources: Vec<(&str, &[u8])> =
                packages.iter().map(|(name, text)| (name.as_str(), text.as_slice())).collect();
            let calls: Vec<(&[u8], &[u8])> = parents.iter().map(|parent| (parent.as_slice(), b"".as_slice())).collect();
            let outside = front::plain_outside(&declared);
            let lowered = match mago_native::php::lower_linked(&sources, &[], &calls, &outside, 0) {
                Ok(lowered) => lowered,
                Err(unsupported) => return Ok(refuse(&unsupported.to_string())),
            };
            for parent in &parents {
                let found = lowered.classes.iter().find(|class| class.name.eq_ignore_ascii_case(parent));
                if let Some(found) = found {
                    plain.insert(parent.clone(), front::Plain { name: parent.clone(), fields: found.fields.clone() });
                }
            }
        }
        // One thread lowers a page's program, so two builds of one app give it the same bytes, which a browser keeps.
        let one = rayon::ThreadPoolBuilder::new().num_threads(1).stack_size(configuration.stack_size).build()?;
        // A generic class or method is compiled for each set of type arguments the code uses, which lowering finds, so
        // it lowers the program again until it finds no more.
        let mut used = BTreeSet::new();
        let program = 'program: loop {
            let (program, plain, children, interfaces, made) = loop {
                let tables = match front::Tables::new(
                    declared.clone(),
                    &used,
                    self.program.as_deref(),
                    self.records.as_deref(),
                    &bindings,
                    self.tests,
                    plain.clone(),
                ) {
                    Ok(tables) => tables,
                    Err(message) => return Ok(refuse(&message)),
                };
                let mut functions = Vec::new();
                let mut plain = BTreeSet::new();
                let mut found = used.clone();
                let lower =
                    || server.checked_programs(sources, |checked, codebase| front::lower(checked, codebase, &tables));
                for file in if self.pages { one.install(lower) } else { lower() }? {
                    match file {
                        Ok(Ok(lowered)) => {
                            functions.extend(lowered.functions);
                            found.extend(lowered.used);
                            plain.extend(lowered.plain);
                        }
                        Ok(Err(unsupported)) => return Ok(refuse(&unsupported.to_string())),
                        Err(issues) => return Ok(refuse_all(&issues)),
                    }
                }
                if found == used {
                    let children = tables.plain_children();
                    let interfaces = tables.plain_interfaces();
                    let made = tables.plain_made();
                    break (tables.program(functions), plain, children, interfaces, made);
                }
                if found.len() > SPECIALIZATIONS {
                    return Ok(refuse("A generic class or method uses itself with a new type argument without end."));
                }
                used = found;
            };

            let includes = front::includes_files(&used);
            break if plain.is_empty() && !includes {
                program
            } else {
                let stubs: Vec<(String, Vec<u8>)> = children
                    .iter()
                    .map(|child| (format!("stub {}", String::from_utf8_lossy(&child.name)), stub_source(child)))
                    .collect();
                let sources: Vec<(&str, &[u8])> =
                    packages.iter().chain(&stubs).map(|(name, text)| (name.as_str(), text.as_slice())).collect();
                let calls: Vec<(&[u8], &[u8])> = plain
                    .iter()
                    .map(|(class, method)| (class.as_slice(), method.as_slice()))
                    .chain(hosted.iter().map(|(class, method)| (class.as_slice(), method.as_slice())))
                    .collect();
                let mut outside = front::plain_outside(&declared);
                outside.includes = includes;
                outside.records =
                    self.records.as_ref().map(|class| class.replace('.', "\\").to_ascii_lowercase().into_bytes());
                outside.stubs = children
                    .iter()
                    .map(|child| (child.name.clone(), program.classes[child.class.0].name.clone()))
                    .collect();
                outside.interfaces = interfaces
                    .iter()
                    .map(|interface| {
                        (interface.name.clone(), interface.methods.iter().map(|held| held.name.clone()).collect())
                    })
                    .collect();
                match mago_native::php::lower_linked(&sources, &[], &calls, &outside, 0) {
                    Ok(linked) => {
                        // A generic class the files make by its name is compiled with its bounds as type arguments.
                        let raw: Vec<_> = front::plain_raw(&declared, &linked.made_by_name)
                            .into_iter()
                            .filter(|specialization| !used.contains(specialization))
                            .collect();
                        if !raw.is_empty() {
                            used.extend(raw);
                            continue 'program;
                        }
                        // A file the program includes makes any class of the program by its name.
                        let made: Vec<_> = made
                            .into_iter()
                            .filter(|held| includes || linked.made_by_name.contains(&held.name))
                            .collect();
                        mago_native::package::join(
                            program,
                            linked.classes,
                            linked.functions,
                            &linked.slots,
                            &children,
                            &interfaces,
                            &made,
                        )
                    }
                    Err(unsupported) => return Ok(refuse(&unsupported.to_string())),
                }
            };
        };

        if self.pages {
            let written = std::fs::read(&self.runtime)
                .map_err(|error| format!("{} could not be read: {error}.", self.runtime.display()))
                .and_then(|runtime| {
                    mago_native::llvm::write_browser_program(
                        &program,
                        pages.len(),
                        &runtime,
                        &self.system,
                        &self.executable,
                    )
                })
                .and_then(|written| {
                    if let (Some(kept), Some(key)) = (&self.kept, &key) {
                        keep_pages(kept, key, &written)?;
                    }

                    pack(&workspace, &workspace.join(PAGE_FILES), &written, &packed)
                });
            server.leak();

            return Ok(written.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS));
        }
        let system = if cfg!(target_os = "macos") {
            System::MacOs { sdk: self.system }
        } else {
            System::Musl { libraries: self.system }
        };
        let object = self.executable.with_extension("o");
        let level = if configuration.quick { Level::Quick } else { Level::Full };
        let written = if mago_native::web::serves(&program) {
            mago_native::llvm::write_web_object(&program, &serde_json::to_vec(&configuration.server)?, level, &object)
        } else {
            mago_native::llvm::write_object(&program, level, &object)
        };
        // The program exits or becomes another next, so the analysis is not freed piece by piece.
        server.leak();
        let linked = written
            .and_then(|()| mago_native::link::link(&object, &self.runtime, &libraries, &system, &self.executable))
            .and_then(|()| match (&self.kept, &key) {
                (Some(kept), Some(key)) => std::fs::write(kept, of_written(key, &self.executable))
                    .map_err(|error| format!("{} could not be written: {error}.", kept.display())),
                _ => Ok(()),
            });

        Ok(linked.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS))
    }
}

impl NativeCommand {
    /// A hash of all the program is compiled from: each of the project's files that `inputs` takes, the server's
    /// settings, the libraries it links and `sharp` itself.
    fn inputs(
        &self,
        database: &Database<'_>,
        inputs: &dyn Fn(&File) -> bool,
        pages: &[String],
        server: &[u8],
    ) -> String {
        let mut hash = Sha256::new();
        for file in database.files().filter(|file| inputs(file)) {
            for text in [file.name.as_ref(), file.contents()] {
                hash.update(text.len().to_le_bytes());
                hash.update(text);
            }
            hash.update([u8::from(file.file_type == FileType::Host)]);
        }
        let sharp = std::env::current_exe().unwrap_or_default();
        for file in [&sharp, &self.runtime, &self.system] {
            hash.update(of_written("", file));
        }
        hash.update(format!("{pages:?} {:?} {:?} {:?} {}", self.program, self.host, self.records, self.tests));
        hash.update(server);

        hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The key with the size and the time of the file, which another write of the file changes.
fn of_written(key: &str, file: &Path) -> String {
    let Ok(held) = std::fs::metadata(file) else { return String::new() };
    let time = held.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();

    format!("{key} {} {}", held.len(), time.as_nanos())
}

/// The modules of the pages as [`keep_pages`] kept them under the key, or none where it kept others.
fn kept_pages(kept: &Path, key: &str) -> Option<Pages> {
    let held = std::fs::read(kept).ok()?;
    let held = held.strip_prefix(key.as_bytes())?;
    let (pages, _) = bincode::serde::decode_from_slice(held, bincode::config::standard()).ok()?;

    Some(pages)
}

fn keep_pages(kept: &Path, key: &str, pages: &Pages) -> Result<(), String> {
    let mut text = key.as_bytes().to_vec();
    bincode::serde::encode_into_std_write(pages, &mut text, bincode::config::standard())
        .map_err(|error| error.to_string())?;

    std::fs::write(kept, text).map_err(|error| format!("{} could not be written: {error}.", kept.display()))
}

/// The folder of `bin/` that holds this machine's executable, as `macos-arm64`.
fn bin_platform() -> &'static str {
    match this_platform() {
        "osx-arm64" => "macos-arm64",
        other => other,
    }
}

/// The folder of the files the project's pages load, which the web serves.
const PAGE_FILES: &str = "public/_app";

/// Whether the project at `root` is a web app with a page that runs in the browser.
pub(crate) fn has_pages(root: &Path) -> bool {
    let app = root.join("app");

    app.join("Web.sharp").is_file()
        && walkdir::WalkDir::new(app).into_iter().flatten().any(|entry| {
            entry.path().extension().is_some_and(|extension| extension == "sharphtml")
                && std::fs::read(entry.path()).is_ok_and(|source| runs_in_browser(&source))
        })
}

/// Whether the project at `root` is built into an executable of its own: a console app, or a web app with pages.
pub(crate) fn is_native_project(root: &Path) -> bool {
    is_console_project(root) || has_pages(root)
}

/// Whether the project at `root` is a console app: it has `app/Commands.sharp` and no `app/Web.sharp`.
pub(crate) fn is_console_project(root: &Path) -> bool {
    root.join("app/Commands.sharp").is_file() && !root.join("app/Web.sharp").is_file()
}

/// The project's one executable for this machine, `bin/<platform>/<name>` in the project's folder, named after the project.
pub(crate) fn project_executable(root: &Path) -> PathBuf {
    let named = project_name(root).unwrap_or_default();
    let name = named.rsplit('/').next().filter(|name| !name.is_empty()).map(str::to_owned);
    let name = name
        .or_else(|| root.file_name().map(|folder| folder.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "app".to_owned());

    root.join("bin").join(bin_platform()).join(name)
}

/// Compiles the project at `root` from `server`, the analysis the build that just ran holds, into its one executable,
/// and says where it is and how big. The pages of a web app are compiled beside it, for the browser.
pub(crate) fn write_project_executable(
    install: &Install,
    root: &Path,
    server: Option<Server>,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let executable = project_executable(root);
    let publishing = configuration.publishing;
    let (code, pages) = if has_pages(root) {
        std::thread::scope(|threads| {
            let pages = std::thread::Builder::new()
                .stack_size(configuration.stack_size)
                .spawn_scoped(threads, || compile_the_pages(install, root, configuration.clone(), color_choice))
                .unwrap_or_else(|error| panic!("the thread that compiles the pages could not start: {error}"));
            let code = compile_into(install, root, &executable, None, server, configuration.clone(), color_choice);

            (code, pages.join().unwrap_or(Ok(ExitCode::FAILURE)))
        })
    } else {
        let file = Some("app/Commands.sharp");

        (compile_into(install, root, &executable, file, server, configuration, color_choice), Ok(ExitCode::SUCCESS))
    };
    for code in [code?, pages?] {
        if code != ExitCode::SUCCESS {
            return Ok(code);
        }
    }
    // The object the linker read is no part of what the project ships.
    std::fs::remove_file(executable.with_extension("o")).ok();
    let bytes = std::fs::metadata(&executable).map_or(0, |written| written.len());
    let megabytes = bytes as f64 / 1_000_000.0;
    if !publishing {
        let shown = executable.strip_prefix(root).unwrap_or(&executable);
        tracing::info!("Built {}, {megabytes:.1} MB.", shown.display());

        return Ok(ExitCode::SUCCESS);
    }
    match link_published(root, &executable) {
        Ok(link) => {
            let shown = link.strip_prefix(root).unwrap_or(&link);
            tracing::info!("Published {}, {megabytes:.1} MB.", shown.display());

            Ok(ExitCode::SUCCESS)
        }
        Err(message) => {
            eprintln!("error: {message}");

            Ok(ExitCode::FAILURE)
        }
    }
}

/// Links the published app by its own name, `bin/<name>`, to the executable of this machine's platform, and gives the
/// link. A file of the project's own at that name stays, and refuses the publish.
fn link_published(root: &Path, executable: &Path) -> Result<PathBuf, String> {
    let name = executable.file_name().unwrap_or_default();
    let link = root.join("bin").join(name);
    match std::fs::symlink_metadata(&link) {
        Ok(found) if found.file_type().is_symlink() => {
            std::fs::remove_file(&link)
                .map_err(|error| format!("{} could not be replaced: {error}.", link.display()))?;
        }
        Ok(_) => {
            return Err(format!(
                "{} is the project's own file, so sharp publish can't link the app there. Move it away.",
                link.display()
            ));
        }
        Err(_) => {}
    }
    let target = Path::new(bin_platform()).join(name);
    std::os::unix::fs::symlink(&target, &link)
        .map_err(|error| format!("{} could not be linked to {}: {error}.", link.display(), target.display()))?;

    Ok(link)
}

/// Compiles the pages of the project at `root` for the browser, and writes the files they load.
fn compile_the_pages(
    install: &Install,
    root: &Path,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let (runtime, system) = install.browser();
    let program = root.join(unit::COMPILED_FOLDER).join("native").join("pages.wasm");
    if let Some(missing) = missing(&[&runtime, &system], &program) {
        return Ok(missing);
    }
    let compile = NativeCommand {
        kept: Some(program.with_extension("kept")),
        executable: program,
        runtime,
        system,
        records: None,
        program: None,
        tests: false,
        host: None,
        pages: true,
    };

    compile.execute(configuration, color_choice)
}

/// What `sharp` exits with when a file of `held` is missing or the folder of `written` can't be made, or none.
fn missing(held: &[&Path], written: &Path) -> Option<ExitCode> {
    if let Some(held) = held.iter().find(|held| !held.exists()) {
        eprintln!("error: {} is missing, so this install can't build a program.", held.display());

        return Some(ExitCode::FAILURE);
    }
    let folder = written.parent()?;
    let error = std::fs::create_dir_all(folder).err()?;
    eprintln!("error: {} could not be written: {error}.", folder.display());

    Some(ExitCode::FAILURE)
}

/// Compiles the program that runs the tests of the web app at `root` whose pages run in the browser, which the engine
/// draws none of, and gives its place, or what `sharp` exits with.
pub(crate) fn compile_tests(
    install: &Install,
    root: &Path,
    server: Option<Server>,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<Result<PathBuf, ExitCode>, Error> {
    let (runtime, system) = install.native(true);
    let executable = root.join(unit::COMPILED_FOLDER).join("native").join("tests");
    if let Some(missing) = missing(&[&runtime, &system], &executable) {
        return Ok(Err(missing));
    }
    let compile = NativeCommand {
        executable: executable.clone(),
        runtime,
        system,
        records: None,
        program: None,
        tests: true,
        host: None,
        pages: false,
        kept: Some(executable.with_extension("kept")),
    };
    let code = compile.execute_from(server, configuration, color_choice)?;

    Ok(if code == ExitCode::SUCCESS { Ok(executable) } else { Err(code) })
}

/// Compiles the program `file` of the project at `root` into `executable`, linking the install's runtime, or its web
/// app when `file` is none.
pub(crate) fn compile_into(
    install: &Install,
    root: &Path,
    executable: &Path,
    file: Option<&str>,
    server: Option<Server>,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    // The classes of a web app read requests, whatever program of it they are compiled into.
    let (runtime, system) = install.native(root.join(mago_native::web::ENTRY).is_file());
    if let Some(missing) = missing(&[&runtime, &system], executable) {
        return Ok(missing);
    }
    let program = file.map(Path::new).map(|file| file.strip_prefix(root).unwrap_or(file));
    // `bin/` is what the app ships, so what the last build was of stands beside the other files of the build.
    let kept = root.join(unit::COMPILED_FOLDER).join("native");
    std::fs::create_dir_all(&kept).ok();
    let kept = executable.file_name().map(|name| kept.join(name).with_extension("kept"));
    let compile = NativeCommand {
        executable: executable.to_path_buf(),
        runtime,
        system,
        records: None,
        program: program.map(|program| program.to_string_lossy().into_owned()),
        tests: false,
        host: None,
        pages: false,
        kept,
    };

    compile.execute_from(server, configuration, color_choice)
}

/// Whether a file of the project or of its packages names one of `functions`, as code or in a string.
fn names_one_of(database: &Database<'_>, functions: &str) -> bool {
    let names: Vec<&[u8]> = functions.lines().map(str::as_bytes).collect();

    database.files().filter(|file| !file.is_standard_library && file.file_type != FileType::Builtin).any(|file| {
        let mut words = file.contents().split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_');

        words.any(|word| names.iter().any(|name| word.eq_ignore_ascii_case(name)))
    })
}

/// The standard library's classes the program names: each one the app calls a static method of or reads a member of,
/// each one it makes, and each one a class of it names after `:`.
#[derive(Default)]
struct Named {
    called: BTreeSet<Vec<u8>>,
    made: BTreeSet<Vec<u8>>,
    extended: BTreeSet<Vec<u8>>,
    /// Whether the app calls a method, which may be an extension's.
    calls_members: bool,
    /// The types a constructor or a binding takes a service of.
    taken: BTreeSet<Vec<u8>>,
    /// The services the app's modules bind, in place of the standard library's.
    bound: BTreeSet<Vec<u8>>,
}

impl Named {
    fn read(&mut self, file: &File, members: bool, app: &NamespaceClasses) {
        let arena = LocalArena::new();
        let program = parse_file(&arena, file);
        let names = NameResolver::new(&arena).resolve_in(
            program,
            app,
            &ChangingMembers::default(),
            &ExternNamespaces::default(),
        );
        self.expressions(Node::Program(program), &names);
        let taken = Node::Program(program).filter_map(|node| {
            let parameters = match node {
                Node::Class(class) => class
                    .members
                    .iter()
                    .filter_map(|member| match member {
                        ClassLikeMember::Method(method) if method.name.value == class.name.value => {
                            Some(&method.parameter_list)
                        }
                        _ => None,
                    })
                    .flat_map(|list| list.parameters.iter())
                    .collect::<Vec<_>>(),
                Node::Binding(binding) => {
                    binding.parameter_list.iter().flat_map(|list| list.parameters.iter()).collect()
                }
                _ => return None,
            };

            Some(parameters.iter().filter_map(|parameter| named(&names, parameter.hint.as_ref()?)).collect::<Vec<_>>())
        });
        self.taken.extend(taken.into_iter().flatten());
        // Only a base module's binding with no `for` replaces the library's for every class.
        if file.name.ends_with(b"/Module.sharp") {
            let bound = Node::Program(program).filter_map(|node| match node {
                Node::Binding(binding) if binding.target.is_none() => named(&names, &binding.service),
                _ => None,
            });
            self.bound.extend(bound);
        }
        // What a class names after `:`, which the program compiles with it, its base class included.
        let heritage = Node::Program(program).filter_map(|node| match node {
            Node::Inheritance(inheritance) => Some(
                inheritance
                    .types
                    .iter()
                    .filter_map(|hint| match hint {
                        Hint::Generic(generic) => names.resolve(&generic.name).map(<[u8]>::to_ascii_lowercase),
                        _ => named(&names, hint),
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        });
        self.made.extend(heritage.into_iter().flatten());
        // A library method may call an interface it takes, whose implementers the program compiles none of.
        let taken = Node::Program(program).filter_map(|node| match node {
            Node::FunctionLikeParameter(parameter) if !members => match parameter.hint.as_ref() {
                Some(Hint::Identifier(name)) => Some(names.get(name).to_ascii_lowercase()),
                _ => None,
            },
            _ => None,
        });
        self.extended.extend(taken);
        // The library calls an override of the app's with an object whose class the app names as a parameter alone.
        let given = Node::Program(program).filter_map(|node| match node {
            Node::Method(method)
                if members && method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Override(_))) =>
            {
                let parameters = method.parameter_list.parameters.iter();

                Some(parameters.filter_map(|parameter| named(&names, parameter.hint.as_ref()?)).collect::<Vec<_>>())
            }
            _ => None,
        });
        self.made.extend(given.into_iter().flatten());
        // A call's type argument, as of `Json.parse<JsonValue>`, names a class the call makes.
        let lists = Node::Program(program).filter_map(|node| match node {
            Node::MethodCall(call) => call.type_arguments.as_ref(),
            _ => None,
        });
        for list in lists {
            let hints = Node::TypeArgumentList(list).filter_map(|node| match node {
                Node::Hint(Hint::Identifier(name)) => names.resolve(name).map(<[u8]>::to_ascii_lowercase),
                _ => None,
            });
            self.made.extend(hints);
        }
        // A property of the app's may hold what the library reads from a text, as the `Date` of a field that is bound.
        let held = Node::Program(program).filter_map(|node| match node {
            Node::Property(property) if members => property.hint().map(|hint| {
                Node::Hint(hint).filter_map(|node| match node {
                    Node::Hint(Hint::Identifier(name)) => names.resolve(name).map(<[u8]>::to_ascii_lowercase),
                    _ => None,
                })
            }),
            _ => None,
        });
        self.made.extend(held.into_iter().flatten());
        // An attribute of the app's is made where reflection reads it, which may be in the library alone.
        let attributes = Node::Program(program).filter_map(|node| match node {
            Node::Attribute(attribute) if members => names.resolve(&attribute.name).map(<[u8]>::to_ascii_lowercase),
            _ => None,
        });
        self.made.extend(attributes);
        // `toBytes` of an extension gives a `Bytes`, which the app may never name.
        let bytes = Node::Program(program).filter_map(|node| match node {
            Node::MethodCall(call) if members => match &call.method {
                ClassLikeMemberSelector::Identifier(name) if name.value == b"toBytes" => Some(()),
                _ => None,
            },
            _ => None,
        });
        if !bytes.is_empty() {
            self.made.insert(b"sharp\\bytes".to_vec());
        }
        // `enumCases` builds each `EnumCase`, which the app may never name.
        let cases = Node::Program(program).filter_map(|node| match node {
            Node::MethodCall(call) if members => match &call.method {
                ClassLikeMemberSelector::Identifier(name) if name.value == b"enumCases" => Some(()),
                _ => None,
            },
            _ => None,
        });
        if !cases.is_empty() {
            self.made.insert(b"sharp\\enumcase".to_vec());
        }
        let constructors = Node::Program(program).filter_map(|node| match node {
            Node::MethodCall(call) => match &call.method {
                ClassLikeMemberSelector::Identifier(name) if name.value == b"constructor" => Some(()),
                _ => None,
            },
            _ => None,
        });
        if !constructors.is_empty() {
            let classes: [&[u8]; 3] = [b"sharp\\constructor", b"sharp\\parameter", b"sharp\\visibility"];
            self.made.extend(classes.map(<[u8]>::to_vec));
        }
        let reflecting: [(&str, &[u8]); 12] = [
            ("properties", b"sharp\\property"),
            ("fields", b"sharp\\field"),
            ("property", b"sharp\\property"),
            ("field", b"sharp\\field"),
            ("methods", b"sharp\\method"),
            ("method", b"sharp\\method"),
            ("getter", b"sharp\\method"),
            ("setter", b"sharp\\method"),
            ("parameters", b"sharp\\parameter"),
            ("constants", b"sharp\\constant"),
            ("attributeData", b"sharp\\attributedata"),
            ("tupleElements", b"sharp\\tupleelement"),
        ];
        for (member, class) in reflecting {
            let calls = Node::Program(program).filter_map(|node| match node {
                Node::MethodCall(call) => match &call.method {
                    ClassLikeMemberSelector::Identifier(name) if name.value == member.as_bytes() => Some(()),
                    _ => None,
                },
                _ => None,
            });
            if !calls.is_empty() {
                self.made.extend([class.to_vec(), b"sharp\\visibility".to_vec()]);
            }
        }
        // `Json.schema` reads its type by reflection in the library, which names none of what that reads.
        let schemas = Node::Program(program).filter_map(|node| match node {
            Node::MethodCall(call) if members => match &call.method {
                ClassLikeMemberSelector::Identifier(name) if name.value == b"schema" => Some(()),
                _ => None,
            },
            _ => None,
        });
        if !schemas.is_empty() {
            let classes: [&[u8]; 7] = [
                b"sharp\\attributedata",
                b"sharp\\constructor",
                b"sharp\\enumcase",
                b"sharp\\field",
                b"sharp\\parameter",
                b"sharp\\property",
                b"sharp\\visibility",
            ];
            self.made.extend(classes.map(<[u8]>::to_vec));
        }
        // A library method that narrows a value to a class reads its members, as of a `Duration` the app never names.
        let narrowed = Node::Program(program).filter_map(|node| match node {
            Node::TypePattern(pattern) if !members => match &pattern.hint {
                Hint::Identifier(name) => Some(names.get(name).to_ascii_lowercase()),
                _ => None,
            },
            _ => None,
        });
        self.made.extend(narrowed);
        // A library class that holds what reflection gives names its class in a type, whose template it needs. So does
        // one that takes a query's lambda, which the compiler makes an `Expression`.
        if !members {
            let held = Node::Program(program).filter_map(|node| match node {
                Node::Hint(Hint::Identifier(name)) => names.resolve(name),
                Node::Hint(Hint::Generic(generic)) => names.resolve(&generic.name),
                _ => None,
            });
            for class in held.into_iter().map(<[u8]>::to_ascii_lowercase) {
                if reflecting.iter().any(|(_, reflected)| *reflected == class) {
                    self.made.extend([class, b"sharp\\visibility".to_vec()]);
                } else if mago_analyzer::query_lambda::is_expression(&class) {
                    self.made.insert(class);
                }
            }
        }
        // A call of an extension's method names no class, so each method call takes the classes of `string`'s and
        // `List`'s, the library's calls too: a request's start splits a `string` before the app calls any.
        let calls = Node::Program(program).filter_map(|node| matches!(node, Node::MethodCall(_)).then_some(()));
        if !calls.is_empty() {
            self.calls_members = true;
            // A call of the app's can give a `Result` it never names, whose failure is a `ParseError`.
            if members {
                self.made.extend([b"sharp\\result".to_vec(), b"sharp\\parseerror".to_vec()]);
            }
        }
    }

    /// The classes `node`'s code makes, calls a static method of or reads a member of.
    fn expressions(&mut self, node: Node<'_, '_>, names: &ResolvedNames<'_>) {
        let classes = node.filter_map(|node| {
            let (made, object) = match node {
                Node::MethodCall(call) => (false, call.object),
                Node::PropertyAccess(access) => (false, access.object),
                Node::Instantiation(instantiation) => (true, instantiation.class),
                _ => return None,
            };
            let name = match object {
                Expression::ConstantAccess(class) if matches!(names.binding(&class.name), Some(Binding::Class)) => {
                    names.get(&class.name)
                }
                Expression::Identifier(class) => names.get(class),
                _ => return None,
            };

            Some((made, name.to_ascii_lowercase()))
        });
        for (made, class) in classes {
            if made {
                self.made.insert(class);
            } else {
                self.called.insert(class);
            }
        }
    }

    /// Names what the module makes for each service taken, which the standard library's does only for one that the app
    /// binds none of. Returns whether it binds any of them.
    fn bind(&mut self, module: &File) -> bool {
        let arena = LocalArena::new();
        let program = parse_file(&arena, module);
        let names = NameResolver::new(&arena).resolve(program);
        let bindings = Node::Program(program).filter_map(|node| match node {
            Node::Binding(binding) => Some(*binding),
            _ => None,
        });
        let mut binds = false;
        for binding in bindings {
            // The compiler writes `Console` itself, so no service of it is built.
            let service = named(&names, &binding.service).filter(|service| service != b"sharp\\io\\console");
            if !service.is_some_and(|service| {
                self.taken.contains(&service) && !(module.is_standard_library && self.bound.contains(&service))
            }) {
                continue;
            }
            binds = true;
            match &binding.value {
                BindingValue::Class(class) => {
                    self.made.insert(names.get(class).to_ascii_lowercase());
                }
                BindingValue::Expression(expression) => {
                    self.expressions(Node::Expression(expression), &names);
                    let taken = binding.parameter_list.iter().flat_map(|list| list.parameters.iter());
                    let taken: Vec<_> = taken.filter_map(|parameter| named(&names, parameter.hint.as_ref()?)).collect();
                    self.taken.extend(taken);
                }
                BindingValue::Classes(_) => {}
            }
        }

        binds
    }

    /// The standard library's files of these classes: of each type a library method takes, only an interface's or an
    /// abstract class's.
    fn files(&self, database: &Database<'_>) -> Vec<File> {
        // A library class's file sits at its name under the library's folder.
        let paths = |classes: &BTreeSet<Vec<u8>>| -> Vec<Vec<u8>> {
            classes
                .iter()
                // The compiler writes the exceptions itself.
                .filter(|class| class.strip_prefix(b"sharp\\").is_some_and(|name| !is_built_in(name)))
                .map(|class| {
                    let path = class.split(|&byte| byte == b'\\').collect::<Vec<_>>().join(&b'/');

                    [b"/".as_slice(), &path, b".sharp"].concat()
                })
                .collect()
        };
        let called = paths(&self.called.union(&self.made).cloned().collect());
        let extended = paths(&self.extended);

        database
            .files()
            .filter(|file| file.is_standard_library)
            .filter(|file| {
                let name = file.name.to_ascii_lowercase();
                called.iter().any(|path| name.ends_with(path))
                    || extended.iter().any(|path| name.ends_with(path)) && what_a_class_extends(file).is_some()
            })
            .map(|file| (*file).clone())
            .collect()
    }
}

/// Whether the program holds the project's file: each under `app/`, and in a test program each under `tests/`.
fn is_compiled(file: &File, tests: bool) -> bool {
    file.name.starts_with(b"app/") || tests && file.name.starts_with(b"tests/")
}

/// Where the standard library keeps the analysis SDK.
const SDK: &[u8] = b"/sharp/analysis/";

/// The file of the class whose `main` a host's program runs.
const HOST_PROGRAM: &[u8] = b"/Sharp/Analysis/HostProgram.sharp";

/// The class the type names.
fn named(names: &ResolvedNames<'_>, hint: &Hint<'_>) -> Option<Vec<u8>> {
    match hint {
        Hint::Identifier(name) => Some(names.get(name).to_ascii_lowercase()),
        _ => None,
    }
}

/// Makes each file of the standard library whose class the program names a source file, so it compiles into the
/// program as the app's own do.
fn compile_library(
    database: &mut Database<'_>,
    is_compiled: &dyn Fn(&File) -> bool,
    tests: bool,
    host: bool,
    page: bool,
) {
    let module = database
        .files()
        .find(|file| file.is_standard_library && file.name.to_ascii_lowercase().ends_with(b"/sharp/module.sharp"))
        .map(|file| (*file).clone());
    // A test's file holds its own module.
    let has_module = |file: &File| {
        file.name.ends_with(b"/Module.sharp")
            || file.name.starts_with(b"tests/") && file.contents().windows(6).any(|word| word == b"module")
    };
    let modules = database.files().filter(|file| is_compiled(file) && has_module(file));
    let modules: Vec<File> = modules.map(|file| (*file).clone()).collect();
    let mut named = Named::default();
    // A bare name of a class of the app's own namespace names that class, not the standard library's of its name.
    let declared: Vec<(Vec<u8>, bool)> = database
        .files()
        .filter(|file| file.name.starts_with(b"app/"))
        .flat_map(|file| declared_classes(&file))
        .map(|name| (name, true))
        .collect();
    let app = NamespaceClasses::new(declared);
    for file in database.files().filter(|file| is_compiled(file)) {
        named.read(&file, true, &app);
    }
    if tests {
        // A check of a comparison calls `Expectations`, which no code writes, and it writes each value with `Json`.
        named.called.extend([b"sharp\\internal\\expectations".to_vec(), b"sharp\\encoding\\json".to_vec()]);
    }
    // A library class the program compiles brings the classes it makes, reads, calls and names after `:`.
    let mut read = BTreeSet::new();
    let mut binds = false;
    // The library's files a native program compiles its own version of.
    let replaced: [(&[u8], &[u8]); 4] = [
        (b"/sharp/data/driverconnection.sharp", front::DRIVER_CONNECTION),
        (b"/sharp/data/entitycode.sharp", front::ENTITY_CODE),
        (b"/sharp/net/systemhttpresponsefeature.sharp", front::RESPONSE_FEATURE),
        (b"/sharp/text/html.sharp", front::BROWSER_HTML),
    ];
    let replaced = if page { &replaced[3..] } else { &replaced[..3] };
    let own: Vec<_> = database
        .files()
        .filter(|file| file.is_standard_library)
        .filter_map(|file| {
            let name = file.name.to_ascii_lowercase();
            let (_, contents) = replaced.iter().find(|(path, _)| name.ends_with(path))?;

            Some((file.id, *contents))
        })
        .collect();
    for (id, contents) in own {
        database.update(id, Cow::Borrowed(contents));
    }
    // A host's file is plain PHP that may name any class of the analysis SDK.
    if host {
        let analysis = database.files().filter(|file| file.is_standard_library).filter_map(|file| {
            let name = file.name.to_ascii_lowercase();
            let at = name.windows(SDK.len()).position(|part| part == SDK)? + 1;
            let class = name[at..].strip_suffix(b".sharp")?;

            Some(class.iter().map(|&byte| if byte == b'/' { b'\\' } else { byte }).collect::<Vec<u8>>())
        });
        named.called.extend(analysis);
    }
    if !page && database.files().any(|file| file.name.as_ref() == mago_native::web::ENTRY.as_bytes()) {
        // The start of each request calls the first, which no code of the app writes. The app reads the body it made
        // without naming `Bytes`, and the response's cookies read a `Duration`.
        let requested: [&[u8]; 3] = [mago_native::web::FEATURE.as_bytes(), b"sharp\\bytes", b"sharp\\time\\duration"];
        named.called.extend(requested.map(<[u8]>::to_vec));
    }
    loop {
        let taken = named.taken.len();
        for own in &modules {
            named.bind(own);
        }
        if let Some(module) = &module {
            binds |= named.bind(module);
        }
        let (called, made) = (named.called.clone(), named.made.clone());
        let followed = Named { called, made, extended: named.extended.clone(), ..Named::default() };
        let found: Vec<File> =
            followed.files(database).into_iter().filter(|file| read.insert(file.name.clone())).collect();
        // A binding's own parameter takes a service, which a binding above it may give.
        if found.is_empty() && taken == named.taken.len() {
            break;
        }
        for file in &found {
            // `Json.schema` reflects on the app's classes, so what its file calls is made as the app's own calls are.
            named.read(file, file.name.ends_with(b"/JsonSchema.sharp"), &app);
        }
    }
    // Added last, so no class an extension's method makes is followed: most of them the app never calls.
    if named.calls_members {
        // `ListMembers.parallel` makes a `ParallelList`, and the last two are the enums those members' parameters default
        // to.
        let extensions: [&[u8]; 9] = [
            b"sharp\\iterablemembers",
            b"sharp\\listmembers",
            b"sharp\\parallellist",
            b"sharp\\text\\stringmembers",
            b"sharp\\int",
            b"sharp\\float",
            b"sharp\\classmembers",
            b"sharp\\byteorder",
            b"sharp\\text\\normalizationform",
        ];
        named.called.extend(extensions.map(<[u8]>::to_vec));
    }
    for mut file in named.files(database).into_iter().chain(module.filter(|_| binds)) {
        file.file_type = FileType::Host;
        database.add(file);
    }
}

/// The file of the class whose `main` the pages' program runs, which [`compile_pages`] writes.
const PAGE_PROGRAM: &str = "app/PageProgram.sharp";

/// Makes each view of the app's pages the one the browser draws, adds the class that starts a page by its name, and
/// gives the files of the app the pages' program holds, each whose class one of them names, and the pages' names.
fn compile_pages(database: &mut Database<'_>, scripts: &Scripts) -> Result<(BTreeSet<Vec<u8>>, Vec<String>), String> {
    database.draw_pages(Side::Browser, scripts);
    let mut pages: Vec<String> = database
        .files()
        .filter(|file| file.name.starts_with(b"app/") && file.name.ends_with(b".sharphtml"))
        .filter(|file| runs_in_browser(file.contents()))
        .filter_map(|file| declared_classes(&file).into_iter().next())
        .map(|class| String::from_utf8_lossy(&class).replace('\\', "."))
        .collect();
    if pages.is_empty() {
        return Err(
            "No view of the project runs in the browser: write `@rendermode InteractiveWebAssembly` first in one."
                .into(),
        );
    }
    pages.sort_unstable();
    // JavaScript calls each page's own method, and `main` names them all, so that each is compiled.
    let (mut imports, mut starts, mut each) = (String::new(), String::new(), String::new());
    for (place, page) in pages.iter().enumerate() {
        imports.push_str(&format!("import {page} as Page{place};\n"));
        starts.push_str(&format!("        PageProgram.page{place}();\n"));
        each.push_str(&format!(
            "\n    private static void page{place}()\n    {{\n        Page{place}.sharpStart();\n    }}\n"
        ));
    }
    let source = format!(
        "namespace SharpPages;\n\n{imports}\npublic class PageProgram\n{{\n    public void main()\n    {{\n{starts}    }}\n{each}}}\n",
    );
    let program =
        File::new(Cow::Borrowed(PAGE_PROGRAM.as_bytes()), FileType::Host, None, Cow::Owned(source.into_bytes()));
    database.add(program);

    let files: Vec<_> = database.files().filter(|file| file.name.starts_with(b"app/")).collect();
    let mut declared: mago_hash::HashMap<Vec<u8>, usize> = mago_hash::HashMap::default();
    for (index, file) in files.iter().enumerate() {
        declared.extend(declared_classes(file).into_iter().map(|class| (class.to_ascii_lowercase(), index)));
    }
    let known: Vec<(Vec<u8>, bool)> = declared.keys().map(|class| (class.clone(), true)).collect();
    let known = NamespaceClasses::new(known);
    let mut reached = BTreeSet::from([PAGE_PROGRAM.as_bytes().to_vec()]);
    let mut left: Vec<usize> =
        files.iter().position(|file| file.name.as_ref() == PAGE_PROGRAM.as_bytes()).into_iter().collect();
    while let Some(index) = left.pop() {
        let arena = LocalArena::new();
        let program = parse_file(&arena, &files[index]);
        let names = NameResolver::new(&arena).resolve_in(
            program,
            &known,
            &ChangingMembers::default(),
            &ExternNamespaces::default(),
        );
        for (_, _, name, _) in names.iter() {
            if let Some(&found) = declared.get(&name.to_ascii_lowercase())
                && reached.insert(files[found].name.to_vec())
            {
                left.push(found);
            }
        }
    }

    Ok((reached, pages))
}

/// Each class the host's file declares, as the program makes it, and each method and `get` hook it declares.
fn hosted_calls(file: &File) -> Vec<(Vec<u8>, Vec<u8>)> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let names = NameResolver::new(&arena).resolve(program);
    let classes = Node::Program(program).filter_map(|node| match node {
        Node::Class(class) => Some((names.get(&class.name).to_ascii_lowercase(), class.members.as_slice())),
        _ => None,
    });

    classes
        .iter()
        .flat_map(|(class, members)| {
            let run = members.iter().filter_map(|member| match member {
                ClassLikeMember::Method(method) => Some(method.name.value.to_vec()),
                ClassLikeMember::Property(Property::Hooked(property)) => {
                    let mut hooks = property.hook_list.hooks.iter();
                    hooks.any(|hook| hook.name.value.eq_ignore_ascii_case(b"get")).then(|| {
                        let name = property.item.variable().name;

                        [b"$", name.strip_prefix(b"$").unwrap_or(name), b"::get"].concat()
                    })
                }
                _ => None,
            });

            std::iter::once(Vec::new()).chain(run).map(|method| (class.clone(), method)).collect::<Vec<_>>()
        })
        .collect()
}

/// The full name of each class-like the file declares.
fn declared_classes(file: &File) -> Vec<Vec<u8>> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let names = NameResolver::new(&arena).resolve(program);
    Node::Program(program).filter_map(|node| {
        let name = match node {
            Node::Class(class) => &class.name,
            Node::Enum(r#enum) => &r#enum.name,
            Node::Struct(r#struct) => &r#struct.name,
            Node::Interface(interface) => &interface.name,
            Node::Event(event) => &event.name,
            _ => return None,
        };

        Some(names.get(name).to_vec())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Extended {
    Interface,
    AbstractClass,
}

/// What the file declares that a class can name after `:`, if it declares such a thing.
fn what_a_class_extends(file: &File) -> Option<Extended> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let extended = Node::Program(program).filter_map(|node| match node {
        Node::Interface(_) => Some(Extended::Interface),
        Node::Class(class) => class.modifiers.contains_abstract().then_some(Extended::AbstractClass),
        _ => None,
    });

    extended.first().copied()
}

/// Whether the class of this name in `Sharp` is an exception the compiler writes.
fn is_built_in(name: &[u8]) -> bool {
    // `Error` is PHP's own, and `Sharp.Error` is an interface.
    let named = |kind: &mago_native::mir::Exception| {
        *kind != mago_native::mir::Exception::Error && kind.name().as_bytes().eq_ignore_ascii_case(name)
    };

    mago_native::mir::Exception::ALL.iter().any(named)
}

fn refuse_all(issues: &IssueCollection) -> ExitCode {
    let messages: Vec<&str> = issues.iter().map(|issue| issue.message.as_str()).collect();

    refuse(&messages.join("\n"))
}

fn refuse(message: &str) -> ExitCode {
    eprintln!("error: {message}");

    ExitCode::FAILURE
}

/// The class of the packages' files that stands for a class of the program, as an empty subclass of the plain PHP
/// class it extends.
fn stub_source(child: &front::PlainChild) -> Vec<u8> {
    let name = String::from_utf8_lossy(&child.name);
    let parent = String::from_utf8_lossy(&child.parent);
    let (space, short) = name.rsplit_once('\\').unwrap_or(("", &name));
    let space = if space.is_empty() { String::new() } else { format!("namespace {space};\n") };

    format!("<?php\n{space}class {short} extends \\{parent} {{}}\n").into_bytes()
}
