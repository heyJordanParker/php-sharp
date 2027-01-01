//! `sharp debug native`, which compiles a project's classes under `app/` to a native executable. Only a build with the `native`
//! feature holds it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_native::front;
use mago_native::link::System;
use mago_reporting::IssueCollection;
use mago_server::Server;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file;

use crate::commands::analyze::decode_prelude;
use crate::commands::analyze::server_settings;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;

/// The functions PHP answers from ICU. A program that names one links ICU, and no other does.
const INTL: &str = include_str!("../../../runtime/intl/names.txt");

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

    /// Writes the program that runs the project's tests, as `sharp test` reads it.
    #[arg(long)]
    pub tests: bool,
}

impl NativeCommand {
    pub fn execute(self, mut configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        // The tests are sources of the test program alone, as they are of `sharp test` alone.
        if self.tests {
            let tests = std::mem::take(&mut configuration.test_paths);
            configuration.source.paths.extend(tests);
        }
        let orchestrator = create_orchestrator(&configuration, color_choice, false, false);
        let mut database = orchestrator.load_database(&configuration.source.workspace, true, None, None)?;
        compile_library(&mut database, self.tests);
        // Only a musl program links ICU yet, so elsewhere these functions are as PHP's without `intl`.
        let intl = (cfg!(target_os = "linux") && names_intl(&database)).then(|| self.runtime.with_file_name("intl"));
        let mut server = Server::new(database.into_static(), decode_prelude, server_settings(&orchestrator));
        server.analyze_changed()?;
        let sources =
            |file: &File| is_compiled(file, self.tests) || file.is_standard_library && file.file_type == FileType::Host;
        let mut declared = Vec::new();
        let mut bindings = Vec::new();
        let declare = |checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata| {
            let classes = front::declare(checked, codebase, self.tests)?;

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
        // A generic class or method is compiled for each set of type arguments the code uses, which lowering finds, so
        // it lowers the program again until it finds no more.
        let mut used = BTreeSet::new();
        let program = loop {
            let tables =
                match front::Tables::new(declared.clone(), &used, self.records.as_deref(), &bindings, self.tests) {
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
        let linked = written
            .and_then(|()| mago_native::link::link(&object, &self.runtime, intl.as_deref(), &system, &self.executable));

        Ok(linked.map_or_else(|message| refuse(&message), |()| ExitCode::SUCCESS))
    }
}

/// Whether a file of the project or of its packages names a function of [`INTL`], as code or in a string.
fn names_intl(database: &Database<'_>) -> bool {
    let names: Vec<&[u8]> = INTL.lines().map(str::as_bytes).collect();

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
    /// The members the code calls or reads, by name.
    reached: BTreeSet<Vec<u8>>,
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
        // A library method no code names is not compiled, so what it names is not part of the program.
        let unused = if members { Vec::new() } else { self.unused_methods(Node::Program(program)) };
        self.expressions(Node::Program(program), &names, &unused);
        if !members {
            let held = Node::Program(program).filter_map(|node| match node {
                Node::PlainProperty(property) => property.hint.as_ref(),
                _ => None,
            });
            for hint in held {
                let classes = Node::Hint(hint).filter_map(|node| match node {
                    Node::Hint(Hint::Identifier(name)) => Some(names.get(name).to_ascii_lowercase()),
                    _ => None,
                });
                self.made.extend(classes);
            }
        }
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
        // What a class names after `:`, whose interfaces and abstract classes the program compiles too.
        let heritage = Node::Program(program).filter_map(|node| match node {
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
        });
        self.extended.extend(heritage.into_iter().flatten());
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
            Node::MethodCall(call) if members => call.type_arguments.as_ref(),
            _ => None,
        });
        for list in lists {
            let hints = Node::TypeArgumentList(list).filter_map(|node| match node {
                Node::Hint(Hint::Identifier(name)) => Some(names.get(name).to_ascii_lowercase()),
                _ => None,
            });
            self.made.extend(hints);
        }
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
            Node::MethodCall(call) if members => match &call.method {
                ClassLikeMemberSelector::Identifier(name) if name.value == b"constructor" => Some(()),
                _ => None,
            },
            _ => None,
        });
        if !constructors.is_empty() {
            let classes: [&[u8]; 3] = [b"sharp\\constructor", b"sharp\\parameter", b"sharp\\visibility"];
            self.made.extend(classes.map(<[u8]>::to_vec));
        }
        let reflecting: [(&str, &[u8]); 11] = [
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
        ];
        for (member, class) in reflecting {
            let calls = Node::Program(program).filter_map(|node| match node {
                Node::MethodCall(call) if members => match &call.method {
                    ClassLikeMemberSelector::Identifier(name) if name.value == member.as_bytes() => Some(()),
                    _ => None,
                },
                _ => None,
            });
            if !calls.is_empty() {
                self.made.extend([class.to_vec(), b"sharp\\visibility".to_vec()]);
            }
        }
        // A call of an extension's method names no class, so each method call takes the classes of `string`'s and
        // `List`'s.
        let calls = Node::Program(program).filter_map(|node| matches!(node, Node::MethodCall(_)).then_some(()));
        if members && !calls.is_empty() {
            self.calls_members = true;
            // A call can give a `Result` the app never names, whose failure is a `ParseError`.
            self.made.extend([b"sharp\\result".to_vec(), b"sharp\\parseerror".to_vec()]);
        }
    }

    /// Where the bodies stand of the methods no code names yet, of each class that names nothing after `:`, whose
    /// methods no base class or interface calls.
    fn unused_methods(&self, node: Node<'_, '_>) -> Vec<Span> {
        let classes = node.filter_map(|node| match node {
            Node::Class(class) if class.inheritance.is_none() => Some(*class),
            _ => None,
        });

        classes
            .iter()
            .flat_map(|class| {
                class.members.iter().filter_map(|member| match member {
                    ClassLikeMember::Method(method)
                        if method.name.value != class.name.value
                            && !method.modifiers.iter().any(|modifier| {
                                matches!(modifier, Modifier::Virtual(_) | Modifier::Abstract(_) | Modifier::Override(_))
                            })
                            && !self.reached.contains(method.name.value) =>
                    {
                        Some(method.body.span())
                    }
                    _ => None,
                })
            })
            .collect()
    }

    /// The members `node`'s code calls or reads, and the classes it makes, calls a static method of or reads a member
    /// of, outside the `unused` bodies.
    fn expressions(&mut self, node: Node<'_, '_>, names: &ResolvedNames<'_>, unused: &[Span]) {
        let used = |node: &Node<'_, '_>| {
            let offset = node.span().start.offset;

            !unused.iter().any(|body| body.start.offset <= offset && offset < body.end.offset)
        };
        let reached = node.filter_map(|node| match node {
            Node::ClassLikeMemberSelector(ClassLikeMemberSelector::Identifier(name)) if used(node) => {
                Some(name.value.to_vec())
            }
            _ => None,
        });
        self.reached.extend(reached);
        let classes = node.filter_map(|node| {
            if !used(node) {
                return None;
            }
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

    /// How much is named, which only grows.
    fn found(&self) -> [usize; 5] {
        [&self.called, &self.made, &self.extended, &self.taken, &self.reached].map(BTreeSet::len)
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
                    self.expressions(Node::Expression(expression), &names, &[]);
                    let taken = binding.parameter_list.iter().flat_map(|list| list.parameters.iter());
                    let taken: Vec<_> = taken.filter_map(|parameter| named(&names, parameter.hint.as_ref()?)).collect();
                    self.taken.extend(taken);
                }
                BindingValue::Classes(_) => {}
            }
        }

        binds
    }

    /// The standard library's files of these classes: of each class it names after `:`, only an interface's or an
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

/// The class the type names.
fn named(names: &ResolvedNames<'_>, hint: &Hint<'_>) -> Option<Vec<u8>> {
    match hint {
        Hint::Identifier(name) => Some(names.get(name).to_ascii_lowercase()),
        _ => None,
    }
}

/// Makes each file of the standard library whose class the program names a source file, so it compiles into the
/// program as the app's own do.
fn compile_library(database: &mut Database<'_>, tests: bool) {
    let module = database
        .files()
        .find(|file| file.is_standard_library && file.name.to_ascii_lowercase().ends_with(b"/sharp/module.sharp"))
        .map(|file| (*file).clone());
    let mut named = Named::default();
    // A bare name of a class of the app's own namespace names that class, not the standard library's of its name.
    let declared: Vec<(Vec<u8>, bool)> = database
        .files()
        .filter(|file| file.name.starts_with(b"app/"))
        .flat_map(|file| declared_classes(&file))
        .map(|name| (name, true))
        .collect();
    let app = NamespaceClasses::new(declared);
    for file in database.files().filter(|file| is_compiled(file, tests)) {
        named.read(&file, true, &app);
    }
    if tests {
        // A check of a comparison calls `Expectations`, which no code writes, and it writes each value with `Json`.
        named.called.extend([b"sharp\\internal\\expectations".to_vec(), b"sharp\\encoding\\json".to_vec()]);
    }
    // A library class the program compiles brings the classes it makes, reads, calls and names after `:`. A body one
    // file reaches may stand in a file read before, so the files are read again until nothing more is found.
    let mut binds = false;
    loop {
        let found = named.found();
        if let Some(module) = &module {
            binds |= named.bind(module);
        }
        let next = Named {
            called: named.called.clone(),
            made: named.made.clone(),
            extended: named.extended.clone(),
            ..Named::default()
        };
        for file in &next.files(database) {
            named.read(file, false, &app);
        }
        if found == named.found() {
            break;
        }
    }
    // Added last, so no class an extension's method makes is followed: most of them the app never calls.
    if named.calls_members {
        // The last two are the enums those members' parameters default to.
        let extensions: [&[u8]; 7] = [
            b"sharp\\listmembers",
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
