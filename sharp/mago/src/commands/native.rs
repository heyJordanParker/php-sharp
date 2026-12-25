//! `sharp debug native`, which compiles a project's classes under `app/` to a native executable. Only a build with the `native`
//! feature holds it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_allocator::LocalArena;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::resolver::NameResolver;
use mago_native::front;
use mago_native::link::System;
use mago_reporting::IssueCollection;
use mago_server::Server;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Node;
use mago_syntax::cst::Program;
use mago_syntax::parser::parse_file;

use crate::commands::analyze::decode_prelude;
use crate::commands::analyze::server_settings;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;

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
}

impl NativeCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        let mut database = orchestrator.load_database(&configuration.source.workspace, true, None, None)?;
        compile_library(&mut database);
        let mut server = Server::new(database.into_static(), decode_prelude, server_settings(&orchestrator));
        server.analyze_changed()?;
        let sources = |file: &File| {
            file.name.starts_with(b"app/") || file.is_standard_library && file.file_type == FileType::Host
        };
        let mut declared = Vec::new();
        for file in server.checked_programs(sources, front::declare)? {
            match file {
                Ok(Ok(classes)) => declared.extend(classes),
                Ok(Err(unsupported)) => return Ok(refuse(&unsupported.to_string())),
                Err(issues) => return Ok(refuse_all(&issues)),
            }
        }
        // A generic class or method is compiled for each set of type arguments the code uses, which lowering finds, so
        // it lowers the program again until it finds no more.
        let mut used = BTreeSet::new();
        let program = loop {
            let tables = match front::Tables::new(declared.clone(), &used, self.records.as_deref()) {
                Ok(tables) => tables,
                Err(message) => return Ok(refuse(&message)),
            };
            let mut functions = Vec::new();
            let mut found = used.clone();
            for file in
                server.checked_programs(sources, |checked, codebase| front::lower(checked, codebase, &tables))?
            {
                match file {
                    Ok(Ok(lowered)) => {
                        functions.extend(lowered.functions);
                        found.extend(lowered.used);
                    }
                    Ok(Err(unsupported)) => return Ok(refuse(&unsupported.to_string())),
                    Err(issues) => return Ok(refuse_all(&issues)),
                }
            }
            if found == used {
                break tables.program(functions);
            }
            if found.len() > SPECIALIZATIONS {
                return Ok(refuse("A generic class or method uses itself with a new type argument without end."));
            }
            used = found;
        };

        let system = if cfg!(target_os = "macos") {
            System::MacOs { sdk: self.system }
        } else {
            System::Musl { libraries: self.system }
        };
        let object = self.executable.with_extension("o");
        let written = if mago_native::web::serves(&program) {
            mago_native::llvm::write_web_object(&program, &serde_json::to_vec(&configuration.server)?, &object)
        } else {
            mago_native::llvm::write_object(&program, &object)
        };
        let linked = written.and_then(|()| mago_native::link::link(&object, &self.runtime, &system, &self.executable));

        Ok(linked.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS))
    }
}

/// Makes each file of the standard library whose class the app calls a static method of, or reads a member of, a
/// source file, so it compiles into the program as the app's own do.
fn compile_library(database: &mut Database<'_>) {
    let mut called = BTreeSet::new();
    let mut named = BTreeSet::new();
    for file in database.files().filter(|file| file.name.starts_with(b"app/")) {
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let names = NameResolver::new(&arena).resolve(program);
        let classes = Node::Program(program).filter_map(|node| {
            let object = match node {
                Node::MethodCall(call) => call.object,
                Node::PropertyAccess(access) => access.object,
                Node::Instantiation(instantiation) => instantiation.class,
                _ => return None,
            };
            match object {
                Expression::ConstantAccess(class) if matches!(names.binding(&class.name), Some(Binding::Class)) => {
                    Some(names.get(&class.name).to_ascii_lowercase())
                }
                Expression::Identifier(class) => Some(names.get(class).to_ascii_lowercase()),
                _ => None,
            }
        });
        called.extend(classes);
        named.extend(heritage(program, &names));
        // `List<T>.parse` gives a `Result`, whose failure is a `ParseError`.
        let generic = Node::Program(program).filter_map(|node| {
            matches!(node, Node::MethodCall(call) if matches!(call.object, Expression::GenericClass(_))).then_some(())
        });
        if !generic.is_empty() {
            called.extend([b"sharp\\result".to_vec(), b"sharp\\parseerror".to_vec()]);
        }
        // A call of an extension's method names no class, so each method call takes the classes of `string`'s and
        // `List`'s.
        if !Node::Program(program).filter_map(|node| matches!(node, Node::MethodCall(_)).then_some(())).is_empty() {
            called.extend([b"sharp\\listmembers".to_vec(), b"sharp\\text\\stringmembers".to_vec()]);
        }
    }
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
    let (mut called, mut named) = (paths(&called), paths(&named));
    // Each round takes the interfaces the files of the round before name after `:`.
    while !called.is_empty() || !named.is_empty() {
        let library: Vec<File> = database
            .files()
            .filter(|file| file.is_standard_library && file.file_type != FileType::Host)
            .filter(|file| {
                let name = file.name.to_ascii_lowercase();
                called.iter().any(|path| name.ends_with(path))
                    || named.iter().any(|path| name.ends_with(path)) && declares_an_interface(file)
            })
            .map(|file| {
                let mut file = (*file).clone();
                file.file_type = FileType::Host;
                file
            })
            .collect();
        let mut inherited = BTreeSet::new();
        for file in &library {
            let arena = LocalArena::new();
            let program = parse_file(&arena, file);
            inherited.extend(heritage(program, &NameResolver::new(&arena).resolve(program)));
        }
        (called, named) = (Vec::new(), paths(&inherited));
        for file in library {
            database.add(file);
        }
    }
}

/// What a file's classes name after `:`, whose interfaces the program compiles too.
fn heritage<'arena>(program: &'arena Program<'arena>, names: &ResolvedNames<'arena>) -> Vec<Vec<u8>> {
    Node::Program(program)
        .filter_map(|node| match node {
            Node::Inheritance(inheritance) => Some(
                inheritance
                    .types
                    .iter()
                    .filter_map(|hint| match hint {
                        Hint::Identifier(name) => Some(names.get(name).to_ascii_lowercase()),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .into_iter()
        .flatten()
        .collect()
}

fn declares_an_interface(file: &File) -> bool {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);

    !Node::Program(program).filter_map(|node| matches!(node, Node::Interface(_)).then_some(())).is_empty()
}

/// Whether the class of this name in `Sharp` is an exception the compiler writes.
fn is_built_in(name: &[u8]) -> bool {
    mago_native::mir::Exception::ALL.iter().any(|kind| kind.name().as_bytes().eq_ignore_ascii_case(name))
}

fn refuse_all(issues: &IssueCollection) -> ExitCode {
    let messages: Vec<&str> = issues.iter().map(|issue| issue.message.as_str()).collect();

    refuse(&messages.join("\n"))
}

fn refuse(message: &str) -> ExitCode {
    eprintln!("error: {message}");

    ExitCode::FAILURE
}
