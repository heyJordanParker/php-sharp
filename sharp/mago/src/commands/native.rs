//! `sharp debug native`, which compiles a project's classes under `app/` to a native executable. Only a build with the `native`
//! feature holds it.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::ColorChoice;
use clap::Parser;
use rayon::prelude::*;

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::loader::Status;
use mago_database::project::this_platform;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_native::front;
use mago_native::link::Library;
use mago_native::link::Ready;
use mago_native::link::System;
use mago_native::llvm::Effort;
use mago_native::llvm::Held;
use mago_native::llvm::Object;
use mago_native::order::Owner;
use mago_native::parts::Parts;
use mago_native::record::Compiled;
use mago_native::record::Declares;
use mago_orchestrator::OrchestratorError;
use mago_orchestrator::service::phase::Phase;
use mago_reporting::IssueCollection;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::unit;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Node;
use mago_syntax::cst::Property;
use mago_syntax::parser::parse_file;

use crate::commands::compile::Alongside;
use crate::commands::compile::configuration_hash;
use crate::commands::compile::restored_server;
use crate::commands::packages::project_name;
use crate::commands::restore::Install;
use crate::config::Configuration;
use crate::consts::BUILD_ID;
use crate::error::Error;
use crate::utils::create_orchestrator;
use mago_server::Server;

mod again;
mod ahead;

pub(crate) use ahead::Ahead;
use ahead::Ended;

/// How many sets of type arguments a program may use before its generics are taken to grow without end.
const SPECIALIZATIONS: usize = 10_000;

#[derive(Parser, Debug, Clone)]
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

    /// Makes the program answer to the name `php` as PHP's command line does, which needs the interpreter's library as
    /// `--runtime`.
    #[arg(long)]
    pub answers_php: bool,

    /// Writes the program as `sharp build` does, sooner than the faster one `sharp publish` writes.
    #[arg(long)]
    pub quick: bool,

    /// The file that says what the executable was compiled from, so a compile of the same writes nothing and one after an
    /// edit compiles the edited files alone.
    #[arg(long)]
    pub record: Option<PathBuf>,
}

impl NativeCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        self.execute_from(None, None, configuration, color_choice)
    }

    /// The folder that keeps the program's objects. A program nobody keeps a record of is written once, so its objects
    /// go once it is linked.
    fn objects(&self) -> PathBuf {
        match &self.record {
            Some(record) => record.with_file_name("objects"),
            None => self.executable.with_extension("objects"),
        }
    }

    fn system(&self) -> System {
        if cfg!(target_os = "macos") {
            System::MacOs { sdk: self.system.clone() }
        } else {
            System::Musl { libraries: self.system.clone() }
        }
    }

    /// Links the parts of a program a build compiled into `executable`.
    fn link_parts(
        &self,
        objects: &[Object],
        libraries: &[Library],
        executable: &Path,
        configuration: &Configuration,
        ready: Option<Ready>,
    ) -> Result<(), String> {
        let system = self.system();
        let Ok(cache) = mago_sharp_lean::cache_root(&configuration.environment) else {
            let objects: Vec<PathBuf> = objects.iter().map(|object| object.path.clone()).collect();

            return mago_native::link::link(&objects, &self.runtime, libraries, &system, executable);
        };
        let images = (cache.join("native"), &BUILD_ID);

        mago_native::link::link_onto_image(
            objects,
            &self.runtime,
            libraries,
            &system,
            executable,
            (&images.0, images.1),
            ready,
        )
    }

    /// Links what a compile wrote into `executable`.
    fn link_written(
        &self,
        written: &Compile,
        libraries: &[Library],
        executable: &Path,
        configuration: &Configuration,
    ) -> Result<(), String> {
        match written {
            Compile::Parts(objects) => self.link_parts(objects, libraries, executable, configuration, None),
            Compile::Whole(objects) => {
                mago_native::link::link(objects, &self.runtime, libraries, &self.system(), executable)
            }
        }
    }

    /// The image an executable at `executable` of a program that links the `libraries` is linked onto, when an earlier
    /// build of any program left it.
    fn ready(&self, libraries: &[Library], executable: &Path, configuration: &Configuration) -> Option<Ready> {
        let cache = mago_sharp_lean::cache_root(&configuration.environment).ok()?;

        Ready::read(&self.runtime, libraries, executable, (&cache.join("native"), &BUILD_ID))
    }

    /// Compiles from `server`, the analysis the build that just ran holds, or else from the one the last build left.
    /// `ahead` is what that build compiled already.
    pub(crate) fn execute_from(
        mut self,
        server: Option<Server>,
        ahead: Option<&Ahead>,
        mut configuration: Configuration,
        color_choice: ColorChoice,
    ) -> Result<ExitCode, Error> {
        // The tests are sources of the test program alone, as they are of `sharp test` alone.
        if self.tests {
            let tests = std::mem::take(&mut configuration.test_paths);
            configuration.source.paths.extend(tests);
        }
        let read = Phase::start("native read");
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        // The analysis the last build of the project left is the one this compile starts from, as `sharp build` does.
        let mut server = match server {
            Some(server) => server,
            None => {
                let mut server = restored_server(&configuration, &orchestrator, None)?.0;
                if self.record.is_some() {
                    server.analyze_changed()?;
                }

                server
            }
        };
        let ended = ahead.and_then(Ahead::ended);
        let (others, inputs) = match &ended {
            // The files it was compiled from are these, so their hash is too.
            Some(Ended::Done(done)) if done.of.shares_files_with(server.database()) => (None, Some(done.inputs)),
            _ => self.record.is_some().then(|| self.inputs(server.database(), &configuration)).transpose()?.unzip(),
        };
        if let (Some(record), Some(inputs)) = (&self.record, &inputs)
            && is_current(record, inputs, &self.executable)
        {
            read.end();
            server.leak();

            return Ok(ExitCode::SUCCESS);
        }
        let objects = self.objects();
        if let Some(Ended::Refused(refused)) = &ended {
            server.leak();

            return Ok(refused.print());
        }
        if let Some(Ended::Done(done)) = &ended
            && Some(done.inputs) == inputs
            && self.replace_executable(&done.executable, &configuration).is_ok()
        {
            read.end();
            server.leak();
            self.keep(inputs);

            return Ok(ExitCode::SUCCESS);
        }
        let again = match (&self.record, others, ended) {
            (_, _, Some(Ended::Failed(why))) => Err(why),
            (Some(record), Some(others), None) => again::prepare(record, &objects, self.program.as_deref(), |_| None)
                .and_then(|prepared| again::compile(&server, &configuration, others, prepared, &objects)),
            _ => Err("nobody keeps what it compiles to".to_owned()),
        };
        let again = again.inspect_err(|why| tracing::debug!("Compiles the whole program, since {why}.")).ok();
        let (written, libraries) = match again {
            Some((written, libraries, _)) => {
                read.end();

                (Ok(Compile::Parts(written)), libraries)
            }
            None => match self.compile_whole(&mut server, None, &configuration, read, others, &objects)? {
                Ok(written) => written,
                Err(refused) => return Ok(refused.print()),
            },
        };
        // The program exits or becomes another next, so the analysis is not freed piece by piece.
        server.leak();
        let link = Phase::start("native link");
        let linked =
            written.and_then(|written| self.link_written(&written, &libraries, &self.executable, &configuration));

        link.end();
        if self.record.is_none() {
            let _ = std::fs::remove_dir_all(&objects);
        }
        if linked.is_ok() {
            self.keep(inputs);
        }

        Ok(linked.map_or_else(|message| Refused(message).print(), |()| ExitCode::SUCCESS))
    }

    /// Names the file `written` as the executable. The system frees the file it replaces once nobody holds it, which takes
    /// longer than the new name does, so a thread nobody waits for holds it until then.
    fn replace_executable(&self, written: &Path, configuration: &Configuration) -> std::io::Result<()> {
        let replaced = std::fs::File::open(&self.executable);
        std::fs::rename(written, &self.executable)?;
        if let Some(freeing) = Alongside::start("replaced-program", configuration, move || drop(replaced)) {
            freeing.leave();
        }

        Ok(())
    }

    /// Writes the record of an executable that was compiled from `inputs`. Without it the next build compiles the program
    /// again, and nothing else is lost.
    fn keep(&self, inputs: Option<[u8; 16]>) {
        if let (Some(record), Some(inputs)) = (&self.record, inputs)
            && let Some(written) = status(&self.executable)
        {
            let _ = record.parent().map_or(Ok(()), std::fs::create_dir_all);
            let _ = std::fs::write(record, [inputs.as_slice(), &written].concat());
        }
    }

    /// The files of a whole compile of the program: those of `database`, with each of the standard library's that the
    /// program compiles in.
    fn gather(&self, mut database: Database<'static>) -> Gathered {
        let named = compile_library(&mut database, self.tests, self.host.is_some());

        Gathered { database, named }
    }

    /// Compiles every file of the program, and gives its objects, which a build keeps in the folder `objects`, and the
    /// libraries it links, or the code of a refusal that was printed. `gathered` is what was gathered of the files of
    /// `server`, when anybody did before.
    fn compile_whole(
        &mut self,
        server: &mut Server,
        gathered: Option<Gathered>,
        configuration: &Configuration,
        read: Phase,
        others: Option<[u8; 16]>,
        objects: &Path,
    ) -> Result<Result<Written, Refused>, Error> {
        let Gathered { database, named } = gathered.unwrap_or_else(|| self.gather(server.database().clone()));
        *server.database_mut() = database;
        let recorded = others.and_then(|others| again::inputs(server, others, named));
        let database = server.database();
        // A host's file declares the classes its program runs, so they compile ahead though no PHP# code names them,
        // with each method and property hook the file's statements may run by name.
        let mut hosted = Vec::new();
        if let Some(host) = &self.host {
            let Some(file) = database.files().find(|file| file.name.as_ref() == host.as_bytes()) else {
                return Ok(Err(Refused::new(&format!("{host} is no file of the project's `app/`."))));
            };
            hosted = hosted_calls(&file);
            let entry = database.files().find(|file| file.is_standard_library && file.name.ends_with(HOST_PROGRAM));
            self.program = entry.map(|file| String::from_utf8_lossy(&file.name).into_owned());
        }
        let has_packages = database.files().any(|file| file.file_type == FileType::Vendored);
        let libraries = recorded
            .as_ref()
            .map_or_else(|| libraries_of(libraries(&database.files().collect::<Vec<_>>())), again::linked);
        // The packages the project installs, which the PHP compiler writes for each class the program names.
        let packages: Vec<(String, Vec<u8>)> = database
            .files()
            .filter(|file| {
                file.name.ends_with(b".php") && (file.file_type == FileType::Vendored || file.name.starts_with(b"app/"))
            })
            .map(|file| (String::from_utf8_lossy(&file.name).into_owned(), file.contents().to_vec()))
            .collect();
        server.analyze_changed()?;
        read.end();
        let lowering = Phase::start("native lowering");
        let sources =
            |file: &File| is_compiled(file, self.tests) || file.is_standard_library && file.file_type == FileType::Host;
        let effects = server.effects();
        let recording = recorded.is_some();
        let answer = |question: &Question, checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata| {
            Ok::<_, front::Unsupported>(match question {
                Question::Declares => {
                    let declared = front::declare(checked, codebase, self.tests, effects)?;
                    let bound = front::bindings(checked, codebase, self.tests)?;
                    let kept = recording.then(|| Declares::of(&declared, &bound)).flatten();

                    Answer::Declares(Declaring { file: checked.file().name.to_vec(), declared, bound, kept })
                }
                Question::Lowers(tables) => Answer::Lowers(front::lower(checked, codebase, tables)?),
            })
        };
        let lowered = server.with_checked_programs(sources, configuration.stack_size, answer, |ask| {
            self.lower(ask, &packages, &hosted)
        })??;
        let Whole { mut program, owners, recorded: lowered } = match lowered {
            Ok(program) => program,
            Err(code) => return Ok(Err(code)),
        };
        // A program of a project with packages starts as PHP's command line where its name is `php`, which its packages
        // start to run their own code.
        if self.answers_php
            && has_packages
            && let Some(main) = program.functions.get_mut(program.main.0)
        {
            let asks = mago_native::mir::Expression::Runtime(
                "sharp_php_command_line",
                mago_native::mir::Type::Bool,
                Vec::new(),
            );
            main.body.insert(0, mago_native::mir::Statement::Evaluate(asks));
        }
        lowering.end();
        let object_phase = Phase::start("native object");
        let effort = if self.quick { Effort::Build } else { Effort::Publish };
        let object = self.executable.with_extension("o");
        let serves = mago_native::web::serves(&program);
        let settings = serves.then(|| serde_json::to_vec(&configuration.server)).transpose()?;
        let parts = if self.quick { Parts::of(&program, settings.as_deref(), &BUILD_ID, &owners) } else { None };
        let written = match (&parts, settings.as_deref()) {
            (Some(parts), settings) => std::thread::scope(|scope| {
                if let (Some(record), Some(inputs), Some(lowered), None) = (&self.record, recorded, lowered, settings) {
                    let (program, owners) = (&program, &owners);
                    scope.spawn(move || again::write(record, inputs, program, lowered, owners, parts));
                }
                let held = Held::read(parts, objects);

                mago_native::llvm::write_parts(&program, settings, parts, true, (objects, held)).map(Compile::Parts)
            }),
            (None, Some(settings)) => {
                mago_native::llvm::write_web_object(&program, settings, effort, &object).map(Compile::Whole)
            }
            (None, None) => mago_native::llvm::write_object(&program, effort, &object).map(Compile::Whole),
        };
        object_phase.end();

        Ok(Ok((written, libraries)))
    }

    /// The hash of all the executable comes from: this compiler, the libraries it links, the settings, and each file of the
    /// project and of the standard library with its bytes. Before it, the hash of all of that but the bytes of the app's
    /// own files.
    fn inputs(&self, database: &Database<'_>, configuration: &Configuration) -> Result<([u8; 16], [u8; 16]), Error> {
        let mut inputs = BUILD_ID.to_vec();
        inputs.extend(configuration_hash(configuration));
        inputs.extend(serde_json::to_vec(&configuration.server)?);
        for path in [&self.runtime, &self.system, &self.executable] {
            inputs.extend(path.as_os_str().as_encoded_bytes());
            inputs.push(0);
        }
        inputs.extend(status(&self.runtime).into_iter().flatten());
        inputs.extend(format!("{:?}{}{}", self.program, self.quick, self.answers_php).into_bytes());
        let mut files: Vec<Arc<File>> = database.files().filter(|file| file.file_type != FileType::Builtin).collect();
        files.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        let mut others = inputs.clone();
        for file in files {
            for held in [&mut inputs, &mut others] {
                held.extend_from_slice(&file.name);
                held.push(0);
            }
            let hash = file.source_hash();
            inputs.extend(hash);
            if !again::is_source(&file) {
                others.extend(hash);
            }
        }

        Ok((unit::source_hash(&others), unit::source_hash(&inputs)))
    }

    /// Lowers the files `ask` asks, with the `packages` they name and what a host's file calls, or refuses with what it
    /// printed.
    fn lower(
        &self,
        ask: &mut Ask<'_>,
        packages: &[(String, Vec<u8>)],
        hosted: &[(Vec<u8>, Vec<u8>)],
    ) -> Result<Result<Whole, Refused>, Error> {
        let mut declared = Vec::new();
        let mut bindings = Vec::new();
        let mut recorded = Some(Vec::new());
        for file in ask(Question::Declares)? {
            match file {
                Ok(Ok(Answer::Declares(file))) => {
                    declared.extend(file.declared);
                    bindings.extend(file.bound);
                    match (&mut recorded, file.kept) {
                        (Some(recorded), Some(kept)) => recorded.push((file.file, kept)),
                        _ => recorded = None,
                    }
                }
                Ok(Ok(Answer::Lowers(_))) => {}
                Ok(Err(unsupported)) => return Ok(Err(Refused::new(&unsupported.to_string()))),
                Err(issues) => return Ok(Err(Refused::all(&issues))),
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
                Err(unsupported) => return Ok(Err(Refused::new(&unsupported.to_string()))),
            };
            for parent in &parents {
                let found = lowered.classes.iter().find(|class| class.name.eq_ignore_ascii_case(parent));
                if let Some(found) = found {
                    plain.insert(parent.clone(), front::Plain { name: parent.clone(), fields: found.fields.clone() });
                }
            }
        }
        // A generic class or method is compiled for each set of type arguments the code uses, which lowering finds, so
        // it lowers the program again until it finds no more.
        let mut used = BTreeSet::new();
        let (program, owners, recorded) = 'program: loop {
            let (program, owners, plain, children, interfaces, made, lowered) = loop {
                let tables = front::Tables::new(
                    declared.clone(),
                    &used,
                    self.program.as_deref(),
                    self.records.as_deref(),
                    &bindings,
                    self.tests,
                    plain.clone(),
                );
                let tables = match tables {
                    Ok(tables) => Arc::new(tables),
                    Err(message) => return Ok(Err(Refused::new(&message))),
                };
                let mut files = Vec::new();
                let mut used_by_file = Vec::new();
                let mut plain = BTreeSet::new();
                let mut found = used.clone();
                for file in ask(Question::Lowers(Arc::clone(&tables)))? {
                    match file {
                        Ok(Ok(Answer::Declares(..))) => {}
                        Ok(Ok(Answer::Lowers(lowered))) => {
                            used_by_file.push(lowered.used.clone());
                            found.extend(lowered.used.iter().cloned());
                            plain.extend(lowered.plain.iter().cloned());
                            files.push(lowered);
                        }
                        Ok(Err(unsupported)) => return Ok(Err(Refused::new(&unsupported.to_string()))),
                        Err(issues) => return Ok(Err(Refused::all(&issues))),
                    }
                }
                if found == used {
                    let (mut children, interfaces, mut made) =
                        (tables.plain_children(), tables.plain_interfaces(), tables.plain_made());
                    let (program, owners) = tables.program(files, (&mut children, &mut made));
                    break (program, owners, plain, children, interfaces, made, (tables, used_by_file));
                }
                if found.len() > SPECIALIZATIONS {
                    return Ok(Err(Refused::new(
                        "A generic class or method uses itself with a new type argument without end.",
                    )));
                }
                used = found;
            };

            let includes = front::includes_files(&used);
            break if plain.is_empty() && !includes {
                // A program without the packages' own code is one whose files a later compile can lower alone.
                let (tables, used_by_file) = lowered;
                let recorded = recorded.map(|recorded| {
                    let files = recorded.into_iter().zip(used_by_file);
                    let files = files.map(|((name, declares), used)| Compiled { name, declares, used }).collect();

                    Lowering { tables, files, used }
                });

                (program, owners, recorded)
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
                        let program = mago_native::package::join(
                            program,
                            linked.classes,
                            linked.functions,
                            &linked.slots,
                            &children,
                            &interfaces,
                            &made,
                        );

                        (program, owners, None)
                    }
                    Err(unsupported) => return Ok(Err(Refused::new(&unsupported.to_string()))),
                }
            };
        };

        Ok(Ok(Whole { program, owners, recorded }))
    }
}

/// The bytes that tell this state of the file at `path` from every other: its size, its times and its place on the disk.
fn status(path: &Path) -> Option<Vec<u8>> {
    let Status(size, changed, file, disk) = Status::of(&std::fs::metadata(path).ok()?);

    Some([size.to_be_bytes(), changed.to_be_bytes(), file.to_be_bytes(), disk.to_be_bytes()].concat())
}

/// Whether `record` says `executable` is the file the compile of `inputs` wrote.
fn is_current(record: &Path, inputs: &[u8; 16], executable: &Path) -> bool {
    std::fs::read(record).is_ok_and(|recorded| {
        recorded.strip_prefix(inputs).is_some_and(|written| status(executable).is_some_and(|held| held == written))
    })
}

/// What the compile asks every file of the program.
enum Question {
    /// What it declares and binds.
    Declares,
    /// The functions of its code, over what the whole program declares.
    Lowers(Arc<front::Tables>),
}

/// The objects of a program, or why they could not be written, and the libraries it links.
type Written = (Result<Compile, String>, Vec<Library>);

/// The objects of a program.
enum Compile {
    /// One for each part of a program a build compiled.
    Parts(Vec<Object>),
    /// Those of a program that compiled as one.
    Whole(Vec<PathBuf>),
}

/// A program lowered from all its files, with the file of the app that each function is of, and what a later compile of
/// one file starts from where it can.
struct Whole {
    program: mago_native::mir::Program,
    owners: Vec<Owner>,
    recorded: Option<Lowering>,
}

/// What the files of a program were lowered over, and what each declares and uses.
struct Lowering {
    tables: Arc<front::Tables>,
    files: Vec<Compiled>,
    used: BTreeSet<front::Specialization>,
}

/// What a file declares and binds, with the bytes a later compile compares it by.
struct Declaring {
    file: Vec<u8>,
    declared: Vec<front::Declared>,
    bound: Vec<front::Bound>,
    kept: Option<Declares>,
}

/// What a file answers to a [`Question`].
enum Answer {
    Declares(Declaring),
    Lowers(front::Lowered),
}

/// Asks every file of the program, and gives each one's answer, in the order of the files' names.
type Ask<'asked> = dyn FnMut(Question) -> Result<Vec<Result<Result<Answer, front::Unsupported>, IssueCollection>>, OrchestratorError>
    + 'asked;

/// The folder of `bin/` that holds this machine's executable, as `macos-arm64`.
fn bin_platform() -> &'static str {
    match this_platform() {
        "osx-arm64" => "macos-arm64",
        other => other,
    }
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

/// The file a console project's program starts in.
const PROGRAM: &str = "app/Commands.sharp";

/// The executable of the console project at `root`, for the build of it that starts to compile beside itself. None for a
/// published one, which compiles as one program.
pub(crate) fn ahead(install: &Install, root: &Path, configuration: &Configuration) -> Option<Ahead> {
    let executable = project_executable(root);
    if configuration.publishing {
        return None;
    }

    Some(Ahead::new(compile_of(install, root, &executable, PROGRAM, configuration), configuration.clone()))
}

/// Compiles the console project at `root` from `server`, the analysis the build that just ran holds, into its one
/// executable, and says where it is and how big.
pub(crate) fn write_project_executable(
    install: &Install,
    root: &Path,
    (server, ahead): (Option<Server>, Option<&Ahead>),
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let executable = project_executable(root);
    let publishing = configuration.publishing;
    let with_packages = configuration.source.includes.first().is_some_and(|vendor| root.join(vendor).is_dir());
    let code = compile_into(install, root, &executable, PROGRAM, (server, ahead), configuration, color_choice)?;
    if code != ExitCode::SUCCESS {
        return Ok(code);
    }
    // The object the linker read is no part of what the project ships.
    std::fs::remove_file(executable.with_extension("o")).ok();
    // A project with packages has the file answer to `php` too, where a package starts PHP's command line.
    if with_packages && let Err(message) = link_php(&executable) {
        eprintln!("error: {message}");

        return Ok(ExitCode::FAILURE);
    }
    if !publishing {
        say_built(root);

        return Ok(ExitCode::SUCCESS);
    }
    let megabytes = megabytes(&executable);
    match link_published(root, &executable, with_packages) {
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

/// How big the file at `path` is, in MB.
fn megabytes(path: &Path) -> f64 {
    std::fs::metadata(path).map_or(0, |written| written.len()) as f64 / 1_000_000.0
}

/// Says where the executable of the project at `root` is and how big.
pub(crate) fn say_built(root: &Path) {
    let executable = project_executable(root);
    let shown = executable.strip_prefix(root).unwrap_or(&executable);
    tracing::info!("Built {}, {:.1} MB.", shown.display(), megabytes(&executable));
}

/// The bytes that tell the executable the build of `configuration` left from any other, and the runtime it links from
/// any other. Nothing when one of them is gone.
pub(crate) fn stamp(configuration: &Configuration) -> Vec<u8> {
    let executable = project_executable(&configuration.source.workspace);
    let runtime = Install::find().ok().and_then(|install| status(&install.native().0));
    let (Some(runtime), Some(written)) = (runtime, status(&executable)) else {
        return Vec::new();
    };
    let php = executable.with_file_name("php").is_symlink();

    [runtime, written, vec![u8::from(php), u8::from(configuration.publishing)]].concat()
}

/// Links `php` beside the executable to it, which replaces the link of an earlier build.
fn link_php(executable: &Path) -> Result<(), String> {
    let link = executable.with_file_name("php");
    match std::fs::symlink_metadata(&link) {
        Ok(found) if found.file_type().is_symlink() => std::fs::remove_file(&link)
            .map_err(|error| format!("{} could not be replaced: {error}.", link.display()))?,
        Ok(_) => {
            return Err(format!("{} is the project's own file, so sharp can't link the app there.", link.display()));
        }
        Err(_) => {}
    }
    let target = Path::new(executable.file_name().unwrap_or_default());

    std::os::unix::fs::symlink(target, &link)
        .map_err(|error| format!("{} could not be linked to {}: {error}.", link.display(), target.display()))
}

/// Links the published app by its own name, `bin/<name>`, to the executable of this machine's platform, and by the name
/// `php` where the project has packages, and gives the link by its own name. A file of the project's own at either name
/// stays, and refuses the publish.
fn link_published(root: &Path, executable: &Path, with_packages: bool) -> Result<PathBuf, String> {
    let name = executable.file_name().unwrap_or_default();
    let mut names = vec![name];
    if with_packages {
        names.push(std::ffi::OsStr::new("php"));
    }
    let mut own = root.join("bin").join(name);
    for held in names {
        let link = root.join("bin").join(held);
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
        let target = Path::new(bin_platform()).join(held);
        std::os::unix::fs::symlink(&target, &link)
            .map_err(|error| format!("{} could not be linked to {}: {error}.", link.display(), target.display()))?;
        if held == name {
            own = link;
        }
    }

    Ok(own)
}

/// Compiles the program `file` of the project at `root` into `executable`, linking the install's runtime.
pub(crate) fn compile_into(
    install: &Install,
    root: &Path,
    executable: &Path,
    file: &str,
    (server, ahead): (Option<Server>, Option<&Ahead>),
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let (runtime, system) = install.native();
    for held in [&runtime, &system] {
        if !held.exists() {
            eprintln!("error: {} is missing, so this install can't build a program.", held.display());

            return Ok(ExitCode::FAILURE);
        }
    }
    if let Some(folder) = executable.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        eprintln!("error: {} could not be written: {error}.", folder.display());

        return Ok(ExitCode::FAILURE);
    }
    let compile = compile_of(install, root, executable, file, &configuration);

    compile.execute_from(server, ahead, configuration, color_choice)
}

/// The compile of the program `file` of the project at `root` into `executable`, which links the install's runtime.
fn compile_of(
    install: &Install,
    root: &Path,
    executable: &Path,
    file: &str,
    configuration: &Configuration,
) -> NativeCommand {
    let (runtime, system) = install.native();
    let program = Path::new(file).strip_prefix(root).unwrap_or(Path::new(file));
    let record = executable.file_name().map(|name| {
        let name = [name.as_encoded_bytes(), b".inputs"].concat();

        root.join(unit::COMPILED_FOLDER).join("native").join(String::from_utf8_lossy(&name).into_owned())
    });

    NativeCommand {
        record,
        executable: executable.to_path_buf(),
        runtime,
        system,
        records: None,
        program: Some(program.to_string_lossy().into_owned()),
        tests: false,
        host: None,
        answers_php: true,
        quick: !configuration.publishing,
    }
}

/// A bit for each library a function of which one of `files` names, as code or in a string, when it is a file of the
/// project or of its packages. Only a musl program links these libraries yet, so elsewhere their functions are as PHP's
/// without them.
fn libraries(files: &[Arc<File>]) -> u8 {
    if cfg!(not(target_os = "linux")) {
        return 0;
    }
    let names: Vec<(&[u8], u8)> = Library::ALL
        .into_iter()
        .enumerate()
        .flat_map(|(bit, library)| library.functions().lines().map(move |name| (name.as_bytes(), 1 << bit)))
        .collect();

    files
        .par_iter()
        .filter(|file| !file.is_standard_library && file.file_type != FileType::Builtin)
        .map(|file| {
            let words = file.contents().split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_');
            let named = |word: &[u8]| names.iter().find(|(name, _)| word.eq_ignore_ascii_case(name));

            words.filter_map(named).fold(0, |all, (_, library)| all | library)
        })
        .reduce(|| 0, |all, named| all | named)
}

/// The libraries whose bits [`libraries`] set in `named`.
fn libraries_of(named: u8) -> Vec<Library> {
    Library::ALL
        .into_iter()
        .enumerate()
        .filter(|(bit, _)| named & (1 << bit) != 0)
        .map(|(_, library)| library)
        .collect()
}

/// The standard library's classes the program names: each one the app calls a static method of or reads a member of,
/// each one it makes, and each one a class of it names after `:`.
#[derive(Debug, Default)]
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
    /// What a file of the app names.
    fn of(file: &File, app: &NamespaceClasses) -> Self {
        let mut named = Self::default();
        named.read(file, true, app);

        named
    }

    fn hash(&self) -> [u8; 16] {
        unit::source_hash(format!("{self:?}").as_bytes())
    }

    /// Reads each of `files`, with whether it is read as a file of the app.
    fn read_all<'file>(&mut self, files: impl ParallelIterator<Item = (&'file File, bool)>, app: &NamespaceClasses) {
        let found = files
            .fold(Self::default, |mut named, (file, members)| {
                named.read(file, members, app);

                named
            })
            .reduce(Self::default, |mut all, named| {
                all.extend(named);

                all
            });
        self.extend(found);
    }

    fn extend(&mut self, other: Self) {
        let Self { called, made, extended, calls_members, taken, bound } = other;
        self.called.extend(called);
        self.made.extend(made);
        self.extended.extend(extended);
        self.calls_members |= calls_members;
        self.taken.extend(taken);
        self.bound.extend(bound);
    }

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

    /// Names what the standard library's module makes for each service taken. Returns whether it binds any of them.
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
            if !service.is_some_and(|service| self.taken.contains(&service) && !self.bound.contains(&service)) {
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
fn compile_library(database: &mut Database<'_>, tests: bool, host: bool) -> NamedByApp {
    let module = database
        .files()
        .find(|file| file.is_standard_library && file.name.to_ascii_lowercase().ends_with(b"/sharp/module.sharp"))
        .map(|file| (*file).clone());
    let mut named = Named::default();
    // A bare name of a class of the app's own namespace names that class, not the standard library's of its name.
    let sources: Vec<Arc<File>> = database.files().filter(|file| is_compiled(file, tests)).collect();
    let declared: Vec<(Vec<u8>, bool)> = sources
        .par_iter()
        .filter(|file| file.name.starts_with(b"app/"))
        .flat_map_iter(|file| declared_classes(file))
        .map(|name| (name, true))
        .collect();
    let app = NamespaceClasses::new(declared.iter().cloned());
    let by_file: Vec<([u8; 16], u8, Named)> = sources
        .par_iter()
        .map(|file| {
            let named = Named::of(file, &app);

            (named.hash(), libraries(std::slice::from_ref(file)), named)
        })
        .collect();
    let mut by_app = NamedByApp { classes: declared.into_iter().map(|(name, _)| name).collect(), files: Vec::new() };
    for (file, (hash, libraries, found)) in sources.iter().zip(by_file) {
        by_app.files.push((file.id, hash, libraries));
        named.extend(found);
    }
    if tests {
        // A check of a comparison calls `Expectations`, which no code writes, and it writes each value with `Json`.
        named.called.extend([b"sharp\\internal\\expectations".to_vec(), b"sharp\\encoding\\json".to_vec()]);
    }
    // A library class the program compiles brings the classes it makes, reads, calls and names after `:`.
    let mut read = BTreeSet::new();
    let mut binds = false;
    // The library's files a native program compiles its own version of.
    let replaced: [(&[u8], &[u8]); 3] = [
        (b"/sharp/data/driverconnection.sharp", front::DRIVER_CONNECTION),
        (b"/sharp/data/entitycode.sharp", front::ENTITY_CODE),
        (b"/sharp/net/systemhttpresponsefeature.sharp", front::RESPONSE_FEATURE),
    ];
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
    if database.files().any(|file| file.name.as_ref() == mago_native::web::ENTRY.as_bytes()) {
        // The start of each request calls the first, which no code of the app writes. The app reads the body it made
        // without naming `Bytes`, and the response's cookies read a `Duration`.
        let requested: [&[u8]; 3] = [mago_native::web::FEATURE.as_bytes(), b"sharp\\bytes", b"sharp\\time\\duration"];
        named.called.extend(requested.map(<[u8]>::to_vec));
    }
    loop {
        let taken = named.taken.len();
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
        // `Json.schema` reflects on the app's classes, so what its file calls is made as the app's own calls are.
        named.read_all(found.par_iter().map(|file| (file, file.name.ends_with(b"/JsonSchema.sharp"))), &app);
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

    by_app
}

/// The full name of each class of the app, and of each file of the app the hash of what it names of the standard library
/// and what [`libraries`] gives.
#[derive(Debug)]
struct NamedByApp {
    classes: Vec<Vec<u8>>,
    files: Vec<(FileId, [u8; 16], u8)>,
}

/// The files of a whole compile, and what the app's own name.
#[derive(Debug)]
struct Gathered {
    database: Database<'static>,
    named: NamedByApp,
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

/// Why the compiler refuses a program.
#[derive(Debug)]
struct Refused(String);

impl Refused {
    fn new(message: &str) -> Self {
        Self(message.to_owned())
    }

    fn all(issues: &IssueCollection) -> Self {
        Self(issues.iter().map(|issue| issue.message.as_str()).collect::<Vec<_>>().join("\n"))
    }

    fn print(&self) -> ExitCode {
        eprintln!("error: {}", self.0);

        ExitCode::FAILURE
    }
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
