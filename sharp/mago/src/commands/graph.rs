//! `sharp graph <symbol>...`: what uses a declaration, what it reaches, the listeners of the events it reaches, the
//! tests that name it and its file.

use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::artifacts::CallTarget;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_database::DatabaseReader;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashSet;
use mago_server::Server;
use mago_word::Word;
use mago_word::word;

use crate::commands::read::declaration;
use crate::commands::read::whole;
use crate::commands::show::analyzed;
use crate::commands::show::dotted;
use crate::commands::show::uses;
use crate::config::Configuration;
use crate::error::Error;

/// Show what uses a declaration and what it reaches.
#[derive(Parser, Debug)]
#[command(
    name = "graph",
    about = "Show what uses a declaration and what it reaches.",
    long_about = "Show what uses a declaration, the classes it reaches, the listeners of the events it reaches, the \
                  tests that name it, and its whole file.\n\n\
                  A symbol is a name as `sharp show` takes it, as `Checkout` or `App.Shop.Checkout.pay`."
)]
pub struct GraphCommand {
    /// The declarations' names.
    #[arg(required = true, value_name = "SYMBOL")]
    pub symbols: Vec<String>,

    /// How many steps to follow from the declaration's file.
    #[arg(long, value_name = "N", default_value_t = 3)]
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
        for symbol in &self.symbols {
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
                print!("{}", line("Related tests", tests.into_iter(), ", "));
            }
            let file = server.database().get(&entry)?;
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

fn is_test(path: &str) -> bool {
    path.split('/').any(|part| part == "tests")
}

/// `label: a, b` on a line of its own, or nothing when there is nothing to name.
fn line(label: &str, held: impl Iterator<Item = String>, between: &str) -> String {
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
    /// The classes the files it reaches name, nearest first.
    reached: Vec<String>,
    /// Each event among them with the methods that listen to it.
    listened: Vec<String>,
}

impl Graph {
    /// Follows the classes the file `entry` names, and those their files name, for `depth` steps. An interface or an
    /// abstract class leads to the project's classes of it, which a module or the runtime may give in its place, and an
    /// event leads to the classes that listen to it.
    fn of(server: &Server, entry: FileId, depth: usize) -> Self {
        let codebase = server.codebase();
        let listeners = server.listeners();
        // The project's own class of a name, and not one of a package or of the standard library.
        let own = |class: &ClassLikeMetadata| {
            server.database().get(&class.span.file_id).is_ok_and(|file| {
                file.file_type == FileType::Host && !file.is_standard_library && !file.name.starts_with(b"vendor/")
            })
        };
        let short = |name: &str| name.rsplit('.').next().unwrap_or_default().to_owned();

        let mut graph = Self { reached: Vec::new(), listened: Vec::new() };
        let mut seen: HashSet<Word> =
            codebase.class_likes.values().filter(|class| class.span.file_id == entry).map(|class| class.name).collect();
        let mut files = VecDeque::from([(entry, 0)]);
        while let Some((file, steps)) = files.pop_front() {
            if steps == depth {
                continue;
            }
            let mut names: Vec<Word> = server.resolved_names(file).iter().map(|name| word(name.as_slice())).collect();
            for (_, targets) in server.call_targets(file) {
                names.extend(targets.iter().filter_map(|target| match target {
                    CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, _), .. } => Some(*class),
                    _ => None,
                }));
            }

            let mut next = VecDeque::from_iter(names);
            while let Some(name) = next.pop_front() {
                let Some(class) = codebase.get_class_like(name).filter(|class| own(class)) else {
                    continue;
                };
                if !seen.insert(class.name) {
                    continue;
                }
                let written = dotted(class.original_name.as_bytes());
                graph.reached.push(short(&written));
                files.push_back((class.span.file_id, steps + 1));

                next.extend(codebase.class_likes.values().filter_map(|other| {
                    other
                        .all_parent_interfaces
                        .iter()
                        .chain(&other.all_parent_classes)
                        .any(|parent| *parent == class.name)
                        .then_some(other.name)
                }));

                let heard: Vec<String> = listeners
                    .iter()
                    .filter(|listener| {
                        listener
                            .events
                            .iter()
                            .any(|event| event.split('<').next().unwrap_or_default().replace('\\', ".") == written)
                    })
                    .map(|listener| {
                        next.push_back(listener.class);

                        format!("{}.{}", short(&dotted(listener.class.as_bytes())), dotted(listener.method.as_bytes()))
                    })
                    .collect();
                if !heard.is_empty() {
                    graph.listened.push(format!("{} -> {}", short(&written), heard.join(", ")));
                }
            }
        }

        graph
    }
}
