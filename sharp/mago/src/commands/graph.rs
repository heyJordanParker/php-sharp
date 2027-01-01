//! `sharp graph <symbol>...`: what uses a declaration, what it reaches, the listeners of the events it reaches, its
//! tests, the test nearest to it, how that test is written, and its file.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::artifacts::CallTarget;
use mago_analyzer::reach::TEST_ATTRIBUTE;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::module::BindingMetadata;
use mago_codex::metadata::module::BindingValueMetadata;
use mago_codex::metadata::module::ModuleKind;
use mago_database::DatabaseReader;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashSet;
use mago_server::Server;
use mago_span::Span;
use mago_word::Word;
use mago_word::word;

use crate::commands::map;
use crate::commands::read::declaration;
use crate::commands::read::namespace_named;
use crate::commands::read::whole;
use crate::commands::show::analyzed;
use crate::commands::show::dotted;
use crate::commands::show::signature;
use crate::commands::show::uses;
use crate::config::Configuration;
use crate::error::Error;

/// Show what uses a declaration and what it reaches.
#[derive(Parser, Debug)]
#[command(
    name = "graph",
    about = "Show what uses a declaration and what it reaches.",
    long_about = "Show what uses a declaration, the classes it reaches, the listeners of the events it reaches, the \
                  tests that use it or those events, the test in the folder nearest to its own with that \
                  test's modules and first `[Test]` signature, and its whole file.\n\n\
                  A symbol is a name as `sharp show` takes it, as `Checkout` or `App.Shop.Checkout.pay`. A namespace \
                  shows the namespaces that use it and that it uses, and the signatures of its classes. With no symbol, \
                  show each namespace of the project, with the classes it holds and the namespaces it uses."
)]
pub struct GraphCommand {
    /// The declarations' or namespaces' names. Without one, the project's namespaces are shown.
    #[arg(value_name = "SYMBOL")]
    pub symbols: Vec<String>,

    /// How many steps to follow from the declaration's file.
    #[arg(long, value_name = "N", default_value_t = 1)]
    pub depth: usize,

    /// Don't print the declaration's file.
    #[arg(long)]
    pub no_entry: bool,

    /// Don't name the tests.
    #[arg(long)]
    pub no_tests: bool,
}

impl GraphCommand {
    /// Prints the graph of each symbol, then each symbol's file once. It writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project, or of reading a file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let root = configuration.source.workspace.clone();
        let server = analyzed(configuration, color_choice)?;

        let mut exit = ExitCode::SUCCESS;
        let mut entries: Vec<PathBuf> = Vec::new();
        if self.symbols.is_empty() {
            print!("{}", map::project(&server)?);
        }
        for symbol in &self.symbols {
            if let Some((name, held)) = namespace_named(&server, symbol) {
                print!("{}", map::namespace(&server, &name, &held)?);

                continue;
            }
            let declaration = match declaration(&server, symbol) {
                Ok(declaration) => declaration,
                Err(refused) => {
                    eprintln!("error: {refused}");
                    exit = ExitCode::FAILURE;

                    continue;
                }
            };
            let entry = declaration.span.file_id;
            let graph = Graph::of(&server, entry, self.depth);
            let mut callers = BTreeSet::new();
            let mut tests = BTreeSet::new();
            for used in uses(&server, &declaration).uses {
                if used.file != entry {
                    if is_test(&used.path) {
                        tests.insert(used.path)
                    } else {
                        callers.insert(used.path)
                    };
                }
            }

            println!("# Graph: {} (depth={})", declaration.name, self.depth);
            print!("{}", line("Incoming", callers.into_iter().map(|path| format!("<- {path}")), ", "));
            print!("{}", line("Downstream", graph.reached.into_iter(), ", "));
            print!("{}", line("Events", graph.listened.into_iter(), "; "));
            if !self.no_tests {
                tests.extend(tests_using(&server, &graph.heard));
                print!("{}", line("Related tests", tests.into_iter(), ", "));
            }
            let file = server.database().get(&entry)?;
            if !self.no_tests {
                let nearest = nearest_test(&server, &String::from_utf8_lossy(&file.name));
                if let Some(test) = nearest {
                    print!("Nearest test: {}", conventions(&server, test)?);
                }
            }
            entries.push(root.join(String::from_utf8_lossy(&file.name).as_ref()));
        }
        if !self.no_entry {
            print!("{}", whole(&root, entries)?);
        }
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(exit)
    }
}

pub(crate) fn is_test(path: &str) -> bool {
    path.split('/').any(|part| part == "tests")
}

/// `label: a, b` on a line of its own, or nothing when there is nothing to name.
pub(crate) fn line(label: &str, held: impl Iterator<Item = String>, between: &str) -> String {
    let held: Vec<String> = held.collect();
    if held.is_empty() {
        return String::new();
    }
    let mut line = String::new();
    let _ = writeln!(line, "{label}: {}", held.join(between));

    line
}

/// What the file of a declaration reaches.
struct Graph {
    /// The classes the files it reaches name, nearest first, each with the path of its file.
    reached: Vec<String>,
    /// The events among them and the classes of their listeners.
    heard: HashSet<Word>,
    /// Each event among them with the methods that listen to it.
    listened: Vec<String>,
}

impl Graph {
    /// Follows the classes the file `entry` names, and those their files name, for `depth` steps. A service a module
    /// binds leads to what the binding builds it from, and an event leads to the methods that hear it.
    fn of(server: &Server, entry: FileId, depth: usize) -> Self {
        let codebase = server.codebase();
        let heard_by = heard_by(server);
        let short = |name: &str| name.rsplit('.').next().unwrap_or_default().to_owned();

        let mut reached = Vec::new();
        let mut listened = Vec::new();
        let mut hearing = HashSet::default();
        let mut classes: HashSet<Word> =
            codebase.class_likes.values().filter(|class| class.span.file_id == entry).map(|class| class.name).collect();
        let mut files = VecDeque::from([(entry, 0)]);
        while let Some((file, steps)) = files.pop_front() {
            if steps == depth {
                continue;
            }

            let mut next = VecDeque::from(names(server, file));
            while let Some(name) = next.pop_front() {
                let Some(class) = codebase.get_class_like(name).filter(|class| is_own(server, class)) else {
                    continue;
                };
                if !classes.insert(class.name) {
                    continue;
                }
                let written = dotted(class.original_name.as_bytes());
                if let Ok(file) = server.database().get(&class.span.file_id) {
                    reached.push(format!("{} ({})", short(&written), String::from_utf8_lossy(&file.name)));
                }
                files.push_back((class.span.file_id, steps + 1));
                next.extend(bound(server, class.name, |_| true));

                let mut heard = Vec::new();
                for (event, listener, method) in &heard_by {
                    if *event != written {
                        continue;
                    }
                    next.push_back(*listener);
                    hearing.insert(class.name);
                    hearing.extend(codebase.get_class_like(*listener).map(|listener| listener.name));
                    heard.push(format!("{}.{method}", short(&dotted(listener.as_bytes()))));
                }
                if !heard.is_empty() {
                    listened.push(format!("{} -> {}", short(&written), heard.join(", ")));
                }
            }
        }

        Self { reached, heard: hearing, listened }
    }
}

/// Whether `class` is the project's own, and not one of a package or of the standard library, whose files are the
/// project's own only in the library itself.
pub(crate) fn is_own(server: &Server, class: &ClassLikeMetadata) -> bool {
    server
        .database()
        .get(&class.span.file_id)
        .is_ok_and(|file| file.file_type == FileType::Host && !file.name.starts_with(b"vendor/"))
}

/// The classes `file` names or calls a method of.
pub(crate) fn names(server: &Server, file: FileId) -> Vec<Word> {
    let mut names: Vec<Word> = server.resolved_names(file).iter().map(|name| word(name.as_slice())).collect();
    for (_, targets) in server.call_targets(file) {
        names.extend(targets.iter().filter_map(|target| match target {
            CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, _), .. } => Some(*class),
            _ => None,
        }));
    }

    names
}

/// The bindings of the service `service` in the modules `read`.
pub(crate) fn bindings<'s>(
    server: &'s Server,
    service: Word,
    read: impl Fn(ModuleKind) -> bool + 's,
) -> impl Iterator<Item = &'s BindingMetadata> + 's {
    let codebase = server.codebase();

    codebase.modules.iter().filter(move |module| read(module.kind)).flat_map(|module| &module.bindings).filter(
        move |binding| {
            binding
                .service
                .type_union
                .get_single_named_object()
                .and_then(|serves| codebase.get_class_like(serves.name))
                .is_some_and(|class| class.name == service)
        },
    )
}

/// The classes the modules `read` build the service `service` from.
pub(crate) fn bound(server: &Server, service: Word, read: impl Fn(ModuleKind) -> bool) -> Vec<Word> {
    let mut bound = Vec::new();
    for binding in bindings(server, service, read) {
        match &binding.value {
            BindingValueMetadata::Class(class, _) => bound.push(*class),
            BindingValueMetadata::Classes(classes) => bound.extend(classes.iter().map(|(class, _)| *class)),
            // The classes the expression names, which are the names written inside the binding.
            BindingValueMetadata::Expression(_) => {
                let file = binding.span.file_id;
                let written = server.resolved_names(file).into_iter().filter(|name| {
                    server
                        .name_references(file, name)
                        .iter()
                        .any(|(start, end)| *start >= binding.span.start.offset && *end <= binding.span.end.offset)
                });
                bound.extend(written.map(|name| word(name.as_slice())));
            }
        }
    }

    bound
}

/// Each event with a method of the project that hears it: one an `on` clause names, and one marked `[Listen]`, whose
/// first parameter is the event.
pub(crate) fn heard_by(server: &Server) -> Vec<(String, Word, String)> {
    let codebase = server.codebase();
    let mut heard: Vec<(String, Word, String)> = server
        .listeners()
        .iter()
        .flat_map(|listener| {
            listener.events.iter().map(|event| {
                let event = event.split('<').next().unwrap_or_default().replace('\\', ".");

                (event, listener.class, dotted(listener.method.as_bytes()))
            })
        })
        .collect();
    let mut marked: Vec<(String, Word, String)> = codebase
        .class_likes
        .values()
        .filter(|class| is_own(server, class))
        .flat_map(|class| class.methods.iter().filter_map(|method| listens(codebase, class, *method)))
        .collect();
    marked.sort_unstable_by(|a, b| a.1.as_bytes().cmp(b.1.as_bytes()).then_with(|| a.2.cmp(&b.2)));
    heard.extend(marked);

    heard
}

/// The event the method `method` of `class` hears, when it is marked `[Listen]`.
fn listens(codebase: &CodebaseMetadata, class: &ClassLikeMetadata, method: Word) -> Option<(String, Word, String)> {
    let method = codebase.get_method(class.name, method)?;
    let marked = method.attributes.iter().any(|attribute| {
        dotted(attribute.name.as_bytes()).rsplit('.').next().is_some_and(|name| name.eq_ignore_ascii_case("Listen"))
    });
    if !marked {
        return None;
    }
    let event = method.parameters.first()?.type_metadata.as_ref()?.type_union.get_single_named_object()?;
    let event = codebase.get_class_like(event.name)?;

    Some((dotted(event.original_name.as_bytes()), class.original_name, dotted(method.original_name.as_bytes())))
}

/// The test files that use one of `classes`.
fn tests_using(server: &Server, classes: &HashSet<Word>) -> Vec<String> {
    let codebase = server.codebase();

    server
        .database()
        .files()
        .filter(|file| file.file_type == FileType::Host)
        .map(|file| (file.id, String::from_utf8_lossy(&file.name).into_owned()))
        .filter(|(file, path)| {
            is_test(path)
                && names(server, *file)
                    .into_iter()
                    .any(|name| codebase.get_class_like(name).is_some_and(|class| classes.contains(&class.name)))
        })
        .map(|(_, path)| path)
        .collect()
}

/// The path of the test file `test`, and under it what a test there is written like: the file's test modules, and the
/// signature of its first `[Test]` method.
fn conventions(server: &Server, test: FileId) -> Result<String, Error> {
    let codebase = server.codebase();
    let file = server.database().get(&test)?;
    let contents = String::from_utf8_lossy(file.sharp_source());
    let mut shown = format!("{}\n", String::from_utf8_lossy(&file.name));

    let mut modules: Vec<Span> = codebase
        .modules
        .iter()
        .filter(|module| module.kind == ModuleKind::Test && module.span.file_id == test)
        .map(|module| module.span)
        .collect();
    modules.sort_unstable_by_key(|span| span.start.offset);
    for module in modules {
        for line in contents[module.start.offset as usize..module.end.offset as usize].lines() {
            let _ = writeln!(shown, "  {line}");
        }
    }

    let first = codebase
        .function_likes
        .values()
        .filter(|method| method.span.file_id == test && is_marked_test(method))
        .min_by_key(|method| method.span.start.offset);
    if let Some(method) = first {
        let after = method.attributes.iter().map(|mark| mark.span.end.offset as usize).max().unwrap_or_default();
        let from = contents[after..].find(']').map_or(after, |at| after + at + 1);
        let written = signature(&contents[from..method.span.end.offset as usize]);
        let _ = writeln!(shown, "  [Test]\n  {written}");
    }

    Ok(shown)
}

fn is_marked_test(method: &FunctionLikeMetadata) -> bool {
    method.attributes.iter().any(|mark| mark.name.as_bytes().eq_ignore_ascii_case(TEST_ATTRIBUTE))
}

/// The project's test file in the folder nearest to the one of `entry`: the one that shares the most folders with it,
/// counted below `app/` and `tests/`, and the first by its path among equals.
fn nearest_test(server: &Server, entry: &str) -> Option<FileId> {
    let folders = |path: &str| {
        let mut parts: Vec<String> = path.split('/').map(str::to_owned).collect();
        parts.pop();
        let below = parts.iter().position(|part| part == "app" || part == "tests").map_or(0, |at| at + 1);
        parts.split_off(below)
    };
    let tests: HashSet<FileId> = server
        .codebase()
        .function_likes
        .values()
        .filter(|method| is_marked_test(method))
        .map(|method| method.span.file_id)
        .collect();
    let near = folders(entry);

    server
        .database()
        .files()
        .filter(|file| file.file_type == FileType::Host && tests.contains(&file.id))
        .map(|file| (file.id, String::from_utf8_lossy(&file.name).into_owned()))
        .filter(|(_, path)| is_test(path) && !path.starts_with("vendor/"))
        .min_by_key(|(_, path)| {
            let shared = folders(path).iter().zip(&near).take_while(|(one, other)| one == other).count();

            (Reverse(shared), path.clone())
        })
        .map(|(id, _)| id)
}
