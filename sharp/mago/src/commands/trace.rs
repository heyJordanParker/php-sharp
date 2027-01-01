//! `sharp trace <symbol>...`: the source of everything of the project a method runs, each method once.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::artifacts::CallTarget;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::module::BindingMetadata;
use mago_codex::metadata::module::Lifetime;
use mago_codex::metadata::module::ModuleKind;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_server::Server;
use mago_syntax::dialect::Dialect;
use mago_syntax::lexer::Lexer;
use mago_syntax::settings::LexerSettings;
use mago_syntax::token::TokenKind;
use mago_syntax_core::input::Input;
use mago_word::Word;
use mago_word::word;

use crate::commands::graph::bindings;
use crate::commands::graph::built;
use crate::commands::graph::heard_by;
use crate::commands::graph::is_own;
use crate::commands::graph::is_test;
use crate::commands::read::class_named;
use crate::commands::read::targets;
use crate::commands::show::Declaration;
use crate::commands::show::What;
use crate::commands::show::analyzed;
use crate::commands::show::built_in;
use crate::commands::show::dotted;
use crate::commands::show::file_of;
use crate::commands::show::line_of;
use crate::commands::show::member_start;
use crate::commands::show::signature;
use crate::commands::show::uses;
use crate::config::Configuration;
use crate::error::Error;

/// Print the source of everything a method runs.
#[derive(Parser, Debug)]
#[command(
    name = "trace",
    about = "Print the source of everything a method runs.",
    long_about = "Print the source of everything of the project a method runs, each method once, under its class, \
                  with the fields and constants they read.\n\n\
                  A symbol is a name as `sharp show` takes it, as `Checkout.pay`, or a class, which is all its \
                  methods, or a namespace, which is all its classes. Where several classes could run, the one a symbol \
                  names does."
)]
pub struct TraceCommand {
    /// The methods' names.
    #[arg(required = true, value_name = "SYMBOL")]
    pub symbols: Vec<String>,

    /// Print only the code of this namespace and those under it, and name what runs in others by its signature.
    #[arg(long, value_name = "NAMESPACE")]
    pub within: Option<String>,
}

impl TraceCommand {
    /// Prints what each symbol runs. It writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project, or of reading a file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let server = analyzed(configuration, color_choice)?;

        let mut exit = ExitCode::SUCCESS;
        let mut trace = Trace::new(&server);
        let mut entries = Vec::new();
        for symbol in &self.symbols {
            match targets(&server, symbol) {
                Ok(found) => {
                    trace.chosen.extend(chosen(&server, symbol));
                    entries.extend(found);
                }
                Err(refused) => {
                    eprintln!("error: {refused}");
                    exit = ExitCode::FAILURE;
                }
            }
        }
        for declaration in entries {
            let file = file_of(&server, declaration.span)?;
            let own = file.file_type == FileType::Host;
            let function = matches!(declaration.what, What::Callee(FunctionLikeIdentifier::Function(_)));
            if function || !own && !Dialect::of(&file).is_sharp() {
                eprintln!("error: `{}` is PHP's own or plain PHP, and has no PHP# code to trace.", declaration.name);
                exit = ExitCode::FAILURE;

                continue;
            }
            trace.package = !own;
            trace.test = is_test(&String::from_utf8_lossy(&file.name)).then_some(file.id);
            let (callers, tests) = callers(&server, &declaration);
            if !callers.is_empty() {
                println!("{} is called by {callers}", declaration.name);
            }
            if !tests.is_empty() {
                println!("{} is tested by {tests}", declaration.name);
            }
            trace.entry = class_of(declaration.what).and_then(|class| server.codebase().get_class_like(class));
            trace.namespace = match &self.within {
                Some(within) => within.clone(),
                // A package's code is printed for the symbol alone, so it ends at that symbol's own namespace.
                None if trace.package => namespace_of(&server, declaration.what).unwrap_or_default(),
                None => String::new(),
            };
            match declaration.what {
                What::Callee(FunctionLikeIdentifier::Method(class, method)) => trace.reach(class, method),
                What::Class(name) => trace.whole(name),
                What::Member { class, member } => trace.member(class, member),
                What::Callee(_) => {}
            }
            trace.follow();
            trace.data();
            trace.follow();
        }
        print!("{}", trace.written()?);
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(exit)
    }
}

/// The class `symbol` names, or the one whose member it names.
fn chosen(server: &Server, symbol: &str) -> Option<Word> {
    let owner = || class_named(server, symbol.rsplit_once('.')?.0);

    class_named(server, symbol).or_else(owner).map(|class| class.name)
}

/// The methods outside `tests/` that call `declaration`, under their classes, as `Checkout.pay, refund; Commands.main`,
/// and the classes in `tests/` that do.
fn callers(server: &Server, declaration: &Declaration) -> (String, String) {
    let mut tests = BTreeSet::new();
    let mut callers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for used in uses(server, declaration).uses {
        // A method's other uses read it as a value, as a route does its handler.
        if !used.call && !matches!(declaration.what, What::Callee(_)) {
            continue;
        }
        let within = used.within.split(" through ").next().unwrap_or_default();
        let (class, member) = within.rsplit_once('.').unwrap_or((used.path.as_str(), within));
        if is_test(&used.path) {
            tests.insert(class.to_owned());

            continue;
        }
        callers.entry(class.to_owned()).or_default().insert(member.to_owned());
    }

    let callers = callers
        .into_iter()
        .map(|(class, members)| {
            let members: Vec<String> = members.into_iter().filter(|member| !member.is_empty()).collect();

            if members.is_empty() { class } else { format!("{class}.{}", members.join(", ")) }
        })
        .collect::<Vec<_>>()
        .join("; ");

    (callers, Vec::from_iter(tests).join(", "))
}

/// The class that declares `what`, or that it is.
fn class_of(what: What) -> Option<Word> {
    match what {
        What::Callee(FunctionLikeIdentifier::Method(class, _)) | What::Member { class, .. } | What::Class(class) => {
            Some(class)
        }
        What::Callee(_) => None,
    }
}

/// The namespace of the class that declares `what`.
fn namespace_of(server: &Server, what: What) -> Option<String> {
    let name = dotted(server.codebase().get_class_like(class_of(what)?)?.original_name.as_bytes());

    Some(name.rsplit_once('.').map_or_else(String::new, |(namespace, _)| namespace.to_owned()))
}

/// A piece of a file whose calls are still to follow.
struct Piece {
    file: FileId,
    start: u32,
    end: u32,
}

/// A member a class under its own may write again.
#[derive(Clone, Copy)]
enum Open {
    Method(Word),
    Property(Word),
}

/// The interface whose `dispose` runs when a kept service ends.
const DISPOSABLE: &str = "Sharp\\Disposable";

/// The methods a collection or a sort runs on the values it holds.
const COMPARED: [&str; 3] = ["op_Equality", "op_Comparison", "hash"];

/// What a method runs, as it is found.
struct Trace<'s> {
    server: &'s Server,
    /// The namespace whose code is printed for the symbol followed now, or an empty name for the whole project. What
    /// it runs in others is named by its signature.
    namespace: String,
    /// The class of that symbol, whose code is printed wherever it stands.
    entry: Option<&'s ClassLikeMetadata>,
    /// Whether that symbol is a package's or the standard library's, whose code is printed for it alone.
    package: bool,
    /// The file of that symbol when it is a test's, whose modules serve it.
    test: Option<FileId>,
    /// The signatures of what they run in others, by class and place.
    outside: BTreeMap<String, (Word, BTreeMap<u32, String>)>,
    /// The bindings of each printed class.
    services: HashMap<Word, Vec<&'s BindingMetadata>>,
    /// Each class with a printed member, in the order it was reached.
    classes: Vec<Word>,
    /// The printed members of each class, by where they start, with where they end.
    members: HashMap<Word, BTreeMap<u32, u32>>,
    /// The methods several classes give, by where the method they give starts.
    given: HashMap<(FileId, u32), Vec<String>>,
    /// The classes the printed code names.
    mentioned: HashSet<Word>,
    next: VecDeque<Piece>,
    seen: HashSet<(Word, Word)>,
    /// The methods and properties that run, which a class under theirs may write its own of.
    open: Vec<(Word, Open)>,
    /// The classes the printed code makes, in the order it does.
    made: Vec<Word>,
    /// The methods named by their signatures.
    signed: HashSet<(Word, Word)>,
    /// The classes each file names, with where it names them, and whether `new` stands before the name.
    named: HashMap<FileId, Vec<(u32, Word, bool)>>,
    heard: Vec<(String, Word, String)>,
    /// The classes the symbols name, which run where several could.
    chosen: HashSet<Word>,
    /// Each place whose code isn't followed, with why.
    stopped: BTreeSet<(String, u32, String)>,
}

impl<'s> Trace<'s> {
    fn new(server: &'s Server) -> Self {
        Self {
            server,
            namespace: String::new(),
            entry: None,
            package: false,
            test: None,
            services: HashMap::default(),
            outside: BTreeMap::new(),
            classes: Vec::new(),
            members: HashMap::default(),
            given: HashMap::default(),
            mentioned: HashSet::default(),
            next: VecDeque::new(),
            seen: HashSet::default(),
            open: Vec::new(),
            made: Vec::new(),
            signed: HashSet::default(),
            named: HashMap::default(),
            heard: heard_by(server),
            chosen: HashSet::default(),
            stopped: BTreeSet::new(),
        }
    }

    fn class(&self, name: Word) -> Option<&'s ClassLikeMetadata> {
        let class = self.server.codebase().get_class_like(name)?;
        let short = dotted(class.original_name.as_bytes());
        let short = short.strip_prefix("Sharp.").unwrap_or(&short);

        let read = is_own(self.server, class)
            || self.package && file_of(self.server, class.span).is_ok_and(|file| Dialect::of(&file).is_sharp());

        (read && built_in(short).is_none()).then_some(class)
    }

    fn method(&self, class: Word, method: Word) -> Option<&'s FunctionLikeMetadata> {
        let owner = self.class(class)?;
        let metadata = self.server.codebase().function_likes.get(&(class, method))?;

        // What PHP# adds to a class, as its `parse`, stands where the class does and holds no code.
        (metadata.span != owner.span).then_some(metadata)
    }

    /// Whether `class` stands in the namespace, or under it, or is the symbol's.
    fn inside(&self, class: &ClassLikeMetadata) -> bool {
        if self.entry.is_some_and(|entry| entry.name == class.name) {
            return true;
        }
        let name = dotted(class.original_name.as_bytes());

        name.strip_prefix(self.namespace.as_str())
            .is_some_and(|after| self.namespace.is_empty() || after.starts_with('.'))
    }

    /// The name of `class` and the path of its file.
    fn place(&self, class: &ClassLikeMetadata) -> Result<String, Error> {
        let file = file_of(self.server, class.span)?;

        Ok(format!("{} {}", dotted(class.original_name.as_bytes()), String::from_utf8_lossy(&file.name)))
    }

    /// Whether `file` is a view, whose class the compiler writes.
    fn is_view(&self, file: FileId) -> bool {
        self.server.database().get(&file).is_ok_and(|file| file.name.ends_with(b".sharphtml"))
    }

    /// Names what `class` declares at `start..end` by its signature, and the classes `run` where that holds no code.
    fn name(&mut self, class: &ClassLikeMetadata, start: u32, end: u32, run: &[String]) {
        let Ok(file) = file_of(self.server, class.span) else {
            return;
        };
        let source = String::from_utf8_lossy(file.sharp_source());
        let from = member_start(&source, start as usize);
        let Ok(place) = self.place(class) else {
            return;
        };
        let (_, signatures) = self.outside.entry(place).or_insert_with(|| (class.name, BTreeMap::new()));
        let mut named = on_one_line(&signature(&source[from..end as usize]));
        if !run.is_empty() {
            let _ = write!(named, " -> {}", run.join(", "));
        }
        signatures.insert(start, named);
    }

    /// Prints the line that declares `class` over its members, with its bindings, whose code runs when it is built, the
    /// `dispose` that runs when a service a module keeps ends, and the constructor of its statics.
    fn head(&mut self, class: Word) {
        if !self.members.contains_key(&class) {
            self.classes.push(class);
            self.members.insert(class, BTreeMap::new());
            let serving = self.serving(class);
            for binding in &serving {
                let (file, start, end) = (binding.span.file_id, binding.span.start.offset, binding.span.end.offset);
                self.next.push_back(Piece { file, start, end });
                if binding.lifetime != Lifetime::Transient {
                    self.end(binding);
                }
                for built in built(self.server, binding) {
                    self.make(built);
                }
            }
            self.services.insert(class, serving);
            self.reach(class, word("#statics"));
            if let Some(class) = self.class(class).filter(|class| class.kind.is_enum()) {
                self.values(class);
            }
        }
    }

    /// Notes that an object of `class` is made, which then runs its own of each method and property that runs on a
    /// parent, and of those a parent outside the project declares, which that parent's code calls.
    fn make(&mut self, class: Word) {
        let Some(class) = self.class(class) else {
            return;
        };
        if self.made.contains(&class.name) {
            return;
        }
        self.made.push(class.name);
        for (over, open) in self.open.clone() {
            self.write_again(class, over, open);
        }

        let codebase = self.server.codebase();
        let mut called: Vec<Word> = class
            .overridden_method_ids
            .iter()
            .filter(|(_, parents)| parents.iter().any(|parent| self.class(parent.get_class_name()).is_none()))
            .map(|(method, _)| *method)
            // A `dispose` runs at the end of a `using` or of a kept service alone.
            .filter(|method| method.as_bytes() != b"__construct" && method.as_bytes() != b"dispose")
            .chain(COMPARED.iter().map(|method| class.method_key(word(method))))
            .collect();
        called.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        for method in called {
            if let Some(owner) = codebase.get_declaring_method_class(class.name, method) {
                self.reach(owner, method);
            }
        }
        let mut read: Vec<Word> = class
            .properties
            .keys()
            .filter(|property| {
                class.all_parent_classes.iter().chain(&class.all_parent_interfaces).any(|parent| {
                    self.class(*parent).is_none()
                        && codebase
                            .get_class_like(*parent)
                            .is_some_and(|parent| parent.properties.contains_key(*property))
                })
            })
            .copied()
            .collect();
        read.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        for property in read {
            self.member(class.name, property);
        }
    }

    /// Reaches what `class` writes of its own, or inherits below `over`, in place of the member `open` of `over`.
    fn write_again(&mut self, class: &ClassLikeMetadata, over: Word, open: Open) {
        if !self.is_under(class.name, over) || !self.runs(class.name, over) {
            return;
        }
        let codebase = self.server.codebase();
        match open {
            Open::Method(method) => {
                if let Some(owner) =
                    codebase.get_declaring_method_class(class.name, method).filter(|owner| *owner != over)
                {
                    self.reach(owner, method);
                }
            }
            Open::Property(property) => {
                if let Some(owner) =
                    codebase.get_declaring_property_class(class.name, property).filter(|owner| *owner != over)
                {
                    self.member(owner, property);
                }
            }
        }
    }

    /// Notes that the member `open` of `class` runs, and reaches what each class made under it writes in its place.
    fn open(&mut self, class: Word, open: Open) {
        self.open.push((class, open));
        for made in self.made.clone() {
            if let Some(made) = self.class(made) {
                self.write_again(made, class, open);
            }
        }
    }

    fn is_under(&self, class: Word, over: Word) -> bool {
        self.server.codebase().get_class_like(class).is_some_and(|class| {
            class.all_parent_classes.contains(&over) || class.all_parent_interfaces.contains(&over)
        })
    }

    /// Whether `class` runs in the place of `over`: a class under `over` that a symbol names runs alone.
    fn runs(&self, class: Word, over: Word) -> bool {
        self.chosen.contains(&class) || !self.chosen.iter().any(|chosen| self.is_under(*chosen, over))
    }

    /// The bindings that serve `service`: of the modules in the test's own file, or else of the project's base modules,
    /// and outside a test of each module that is no test's.
    fn serving(&self, service: Word) -> Vec<&'s BindingMetadata> {
        if let Some(test) = self.test {
            let own: Vec<&BindingMetadata> = bindings(self.server, service, move |module| {
                module.kind == ModuleKind::Test && module.span.file_id == test
            })
            .collect();
            if !own.is_empty() {
                return own;
            }

            return bindings(self.server, service, |module| module.kind == ModuleKind::Base).collect();
        }

        bindings(self.server, service, |module| module.kind != ModuleKind::Test).collect()
    }

    /// Reaches the `dispose` of each class `binding` builds its service from.
    fn end(&mut self, binding: &BindingMetadata) {
        let codebase = self.server.codebase();
        let dispose = word("dispose");
        for class in built(self.server, binding) {
            if codebase.class_implements(class, word(DISPOSABLE))
                && let Some(owner) = codebase.get_declaring_method_class(class, dispose)
            {
                self.reach(owner, dispose);
            }
        }
    }

    /// Prints what the printed code only names and that holds data: the cases of an enum, and a class with no method
    /// but its constructor.
    fn data(&mut self) {
        let mut named: Vec<&ClassLikeMetadata> =
            self.mentioned
                .iter()
                .filter(|name| !self.members.contains_key(*name))
                .filter_map(|name| self.class(*name))
                .filter(|class| self.inside(class) && !self.is_view(class.span.file_id))
                .filter(|class| !class.kind.is_interface() && !class.kind.is_trait())
                .filter(|class| {
                    class.kind.is_enum()
                        || class.methods.iter().all(|method| {
                            method.as_bytes() == b"__construct" || self.method(class.name, *method).is_none()
                        })
                })
                .collect();
        named.sort_unstable_by(|a, b| a.original_name.as_bytes().cmp(b.original_name.as_bytes()));
        for class in named {
            self.head(class.name);
            self.reach(class.name, word("__construct"));
            self.values(class);
        }
    }

    /// Prints every property, constant and case `class` declares.
    fn values(&mut self, class: &ClassLikeMetadata) {
        for member in class.properties.keys().chain(class.constants.keys()) {
            self.member(class.name, *member);
        }
        for case in class.enum_cases.values() {
            self.print(class.name, case.span.start.offset, case.span.end.offset);
        }
    }

    /// Prints every member `name` declares, and what they run.
    fn whole(&mut self, name: Word) {
        let Some(class) = self.class(name) else {
            return;
        };
        self.head(class.name);
        for method in &class.methods {
            self.reach(class.name, *method);
        }
        self.values(class);
    }

    /// Prints the piece of `class` at `start..end`. Gives whether it is new.
    fn print(&mut self, class: Word, start: u32, end: u32) -> bool {
        self.head(class);

        self.members.entry(class).or_default().insert(start, end).is_none()
    }

    fn reach(&mut self, class: Word, method: Word) {
        let Some(metadata) = self.method(class, method) else {
            return;
        };
        let name = |class: Word| {
            let class = self.server.codebase().get_class_like(class).map_or(class, |class| class.original_name);
            dotted(class.as_bytes()).rsplit('.').next().unwrap_or_default().to_owned()
        };
        let (file, start, end) = (metadata.span.file_id, metadata.span.start.offset, metadata.span.end.offset);
        if let Some(owner) = self.class(class)
            && !self.inside(owner)
        {
            if self.signed.insert((class, method)) {
                let has_body = metadata.method_metadata.as_ref().is_none_or(|method| method.has_body);
                let (givers, run) = if has_body { Default::default() } else { self.givers(class, method) };
                let run = if run.is_empty() { givers } else { run };
                self.name(owner, start, end, &run.iter().map(|giver| name(*giver)).collect::<Vec<_>>());
            }

            return;
        }
        if !self.seen.insert((class, method)) {
            return;
        }
        // Whoever makes a view shows it, so what it writes runs too.
        if let Some(owner) = self.class(class)
            && self.is_view(file)
        {
            self.print(class, owner.span.start.offset, owner.span.end.offset);
            self.next.push_back(Piece { file, start: owner.span.start.offset, end: owner.span.end.offset });

            return;
        }
        let (givers, run) = self.givers(class, method);
        if !givers.is_empty() {
            let names = givers.iter().map(|giver| name(*giver)).collect();
            self.given.insert((file, start), names);
        }
        self.print(class, start, end);
        self.next.push_back(Piece { file, start, end });
        if let Ok(written) = self.server.database().get(&file)
            && !Dialect::of(&written).is_sharp()
        {
            self.stop(
                file,
                start,
                format!(
                    "`{}` is plain PHP, where a call by a name in a string is not followed",
                    dotted(metadata.original_name.as_bytes())
                ),
            );
        }
        if self.package && self.server.call_targets(file).next().is_none() {
            let name = dotted(metadata.original_name.as_bytes());
            self.stop(
                file,
                start,
                format!("`{name}` is a package's, whose calls the build doesn't read, so name what it calls too"),
            );
        }
        for giver in run {
            self.reach(giver, method);
        }
        if let Some(written) = &metadata.method_metadata {
            if written.is_constructor {
                self.make(class);
            } else if !written.is_static && !written.visibility.is_private() {
                self.open(class, Open::Method(method));
            }
        }
    }

    /// Notes that what stands at `at` of `file` isn't followed, and why.
    fn stop(&mut self, file: FileId, at: u32, why: String) {
        if let Ok(file) = self.server.database().get(&file) {
            self.stopped.insert((String::from_utf8_lossy(&file.name).into_owned(), line_of(&file, at) + 1, why));
        }
    }

    /// The classes under `class` that write `method`, and those of them that run where it is called: the ones of the
    /// classes the symbols name, or else of those a module of the app binds, or else the only one that gives an
    /// abstract method its code.
    fn givers(&self, class: Word, method: Word) -> (Vec<Word>, Vec<Word>) {
        if method.as_bytes().eq_ignore_ascii_case(b"__construct") {
            return (Vec::new(), Vec::new());
        }
        let mut givers: Vec<Word> = self
            .server
            .codebase()
            .class_likes
            .values()
            .filter(|under| under.all_parent_classes.contains(&class) || under.all_parent_interfaces.contains(&class))
            .map(|under| under.name)
            .filter(|class| self.method(*class, method).is_some())
            .collect();
        givers.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let codebase = self.server.codebase();
        let given = |classes: Vec<Word>| {
            let mut given: Vec<Word> = classes
                .into_iter()
                .filter_map(|under| codebase.get_declaring_method_class(under, method))
                .filter(|under| givers.contains(under))
                .collect();
            given.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            given.dedup();

            given
        };
        let mut run = given(self.chosen.iter().copied().filter(|chosen| self.is_under(*chosen, class)).collect());
        if run.is_empty() {
            run = given(self.serving(class).into_iter().flat_map(|binding| built(self.server, binding)).collect());
        }
        let has_body = self
            .method(class, method)
            .and_then(|method| method.method_metadata.as_ref())
            .is_none_or(|method| method.has_body);
        if run.is_empty() && !has_body && givers.len() == 1 {
            run.clone_from(&givers);
        }

        (givers, run)
    }

    /// Prints the property or constant `member` of `class`, with the constructor when that declares it.
    fn member(&mut self, class: Word, member: Word) {
        let Some(owner) = self.class(class) else {
            return;
        };
        let span = owner
            .properties
            .get(&member)
            .and_then(|property| property.span.or(property.name_span))
            .or_else(|| owner.constants.get(&member).map(|constant| constant.span));
        let Some(span) = span else {
            return;
        };
        if self.signed.insert((class, member)) {
            self.open(class, Open::Property(member));
        }
        if span.file_id != owner.span.file_id {
            return;
        }
        let constructor = word("__construct");
        if let Some(metadata) = self.method(class, constructor)
            && metadata.span.start.offset <= span.start.offset
            && span.end.offset <= metadata.span.end.offset
        {
            if self.inside(owner) {
                self.reach(class, constructor);
            }

            return;
        }
        if !self.inside(owner) {
            self.name(owner, span.start.offset, span.end.offset, &[]);

            return;
        }
        if self.print(class, span.start.offset, span.end.offset) {
            self.next.push_back(Piece { file: span.file_id, start: span.start.offset, end: span.end.offset });
        }
    }

    fn follow(&mut self) {
        while let Some(piece) = self.next.pop_front() {
            let within = |start: u32, end: u32| piece.start <= start && end <= piece.end;
            let server = self.server;
            let mut targets: Vec<(u32, CallTarget)> = server
                .call_targets(piece.file)
                .filter(|((start, end), _)| within(*start, *end))
                .flat_map(|((start, _), targets)| targets.iter().map(move |target| (start, *target)))
                .collect();
            targets.sort_by_key(|(start, _)| *start);
            let written = server.database().get(&piece.file).ok();
            let source = written.as_ref().map_or(&[] as &[u8], |file| file.sharp_source());
            for (start, target) in targets {
                let at = start as usize;
                match target {
                    CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. }
                    | CallTarget::MagicMethod { callee: FunctionLikeIdentifier::Method(class, method), .. } => {
                        // Plain PHP writes both names in any letter case.
                        let class = server.codebase().class_key(class);
                        self.reach(class, server.codebase().method_key(class, method));
                    }
                    CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Function(name), .. } => {
                        if let Some(function) = server.codebase().get_function(name)
                            && server.database().get(&function.span.file_id).is_ok_and(|file| {
                                file.file_type == FileType::Host && !file.name.starts_with(b"vendor/")
                            })
                        {
                            let name = dotted(name.as_bytes());
                            self.stop(piece.file, start, format!("`{name}` is a function of plain PHP"));
                        }
                    }
                    // A method read as a value, as a route's handler, runs where the value is called.
                    CallTarget::Member { class, member }
                        if server.codebase().get_method(class, member).is_some() && !is_named_only(&source[..at]) =>
                    {
                        if let Some(owner) = server.codebase().get_class_like(class) {
                            self.reach(owner.name, owner.method_key(member));
                        }
                    }
                    CallTarget::Member { class, member } => self.member(class, member),
                    CallTarget::Property { class, property } => {
                        self.member(class, property);
                        let name = dotted(property.as_bytes());
                        let name = name.trim_start_matches('$');
                        self.stop(piece.file, start, format!("the function `{name}` holds"));
                    }
                    CallTarget::Unknown { member }
                        if source[at..].strip_prefix(member.as_bytes()).is_some_and(|rest| rest.starts_with(b"(")) =>
                    {
                        let name = dotted(member.as_bytes());
                        self.stop(piece.file, start, format!("`{name}`, on a value of no known type"));
                    }
                    _ => {}
                }
            }

            for (at, class, made) in self.named_in(piece.file) {
                if !within(at, at) {
                    continue;
                }
                self.mentioned.insert(class);
                if made {
                    self.reach(class, word("__construct"));
                    self.make(class);
                    // An event's own line holds its constructor.
                    if self.class(class).is_some_and(|class| self.inside(class)) {
                        self.head(class);
                    }
                }
                let Some(event) = self.class(class).map(|class| dotted(class.original_name.as_bytes())) else {
                    continue;
                };
                let hearing: Vec<(Word, String)> = self
                    .heard
                    .iter()
                    .filter(|(heard, ..)| *heard == event)
                    .map(|(_, listener, method)| (*listener, method.clone()))
                    .collect();
                for (listener, method) in hearing {
                    if let Some(listener) = server.codebase().get_class_like(listener) {
                        self.reach(listener.name, word(method.to_ascii_lowercase()));
                    }
                }
            }
        }
    }

    fn named_in(&mut self, file: FileId) -> Vec<(u32, Word, bool)> {
        if let Some(named) = self.named.get(&file) {
            return named.clone();
        }
        let server = self.server;
        let Ok(read) = server.database().get(&file) else {
            return Vec::new();
        };
        let source = read.sharp_source();
        let mut named = Vec::new();
        for name in server.resolved_names(file) {
            let Some(class) = server.codebase().get_class_like(word(name.as_slice())) else {
                continue;
            };
            for (start, _) in server.name_references(file, &name) {
                let made = source[..start as usize].trim_ascii_end().ends_with(b"new");
                named.push((start, class.name, made));
            }
        }
        named.sort_unstable_by_key(|(start, ..)| *start);
        self.named.insert(file, named.clone());

        named
    }

    /// The printed members, under their classes, in the order the calls reach the classes.
    fn written(&self) -> Result<String, Error> {
        let mut shown = String::new();
        for name in &self.classes {
            let (Some(class), Some(members)) = (self.server.codebase().get_class_like(*name), self.members.get(name))
            else {
                continue;
            };
            let file = file_of(self.server, class.span)?;
            let source = String::from_utf8_lossy(file.sharp_source());
            let head = signature(&source[class.span.start.offset as usize..class.span.end.offset as usize]);
            if self.is_view(class.span.file_id) {
                let _ = writeln!(shown, "\n=== {}", String::from_utf8_lossy(&file.name));
                for (number, line) in (1..).zip(String::from_utf8_lossy(file.contents()).lines()) {
                    if !line.trim().is_empty() {
                        let _ = writeln!(shown, "{number} {line}");
                    }
                }

                continue;
            }
            let held = held_lines(&file, source.as_bytes());
            let _ = writeln!(shown, "\n=== {}\n{head}", String::from_utf8_lossy(&file.name));
            for binding in self.services.get(name).into_iter().flatten() {
                let module = file_of(self.server, binding.span)?;
                let (start, end) = (binding.span.start.offset, binding.span.end.offset);
                let written = String::from_utf8_lossy(&module.sharp_source()[start as usize..end as usize]);
                let written = written.split_whitespace().collect::<Vec<_>>().join(" ");
                let name = String::from_utf8_lossy(&module.name);
                let _ = writeln!(shown, " bound at {name}:{}: {written}", line_of(&module, start) + 1);
            }
            let mut until = 0;
            for (start, end) in members {
                // A member inside the one before it is printed with it.
                if *start < until {
                    continue;
                }
                until = *end;
                let from = source[..*start as usize].rfind('\n').map_or(0, |at| at + 1);
                let to = source[*end as usize..].find('\n').map_or(source.len(), |at| *end as usize + at);
                let _ = write!(shown, "{} ", line_of(&file, *start) + 1);
                let mut at = from;
                for line in source[from..to].split('\n') {
                    let starts = at;
                    at += line.len() + 1;
                    if held.contains(&starts) {
                        let _ = writeln!(shown, "{line}");

                        continue;
                    }
                    let written = line.trim();
                    if written.is_empty() {
                        continue;
                    }
                    let level = ((line.len() - line.trim_start().len()) / 4).saturating_sub(1);
                    let _ = writeln!(shown, "{}{written}", " ".repeat(level));
                }
                if let Some(givers) = self.given.get(&(class.span.file_id, *start)) {
                    let _ = writeln!(shown, " -> {}", givers.join(", "));
                }
            }
        }
        let mut named: BTreeMap<String, Vec<&String>> = BTreeMap::new();
        for name in self.mentioned.iter().filter(|name| !self.members.contains_key(*name)) {
            if let Some(class) = self.class(*name) {
                named.insert(self.place(class)?, Vec::new());
            }
        }
        for (place, (name, signatures)) in &self.outside {
            // Another symbol's trace may print what this one only names.
            let printed = |start: &u32| self.members.get(name).is_some_and(|members| members.contains_key(start));
            let left: Vec<&String> =
                signatures.iter().filter(|(start, _)| !printed(start)).map(|(_, signature)| signature).collect();
            if !left.is_empty() {
                named.insert(place.clone(), left);
            }
        }
        let mut outside = String::new();
        for (place, signatures) in named {
            let _ = writeln!(outside, "{place}");
            for signature in signatures {
                let _ = writeln!(outside, " {signature}");
            }
        }
        if !outside.is_empty() {
            let _ = write!(shown, "\n=== Outside\n{outside}");
        }
        if !self.stopped.is_empty() {
            let _ = writeln!(shown, "\n=== Not followed");
            for (name, line, why) in &self.stopped {
                let _ = writeln!(shown, "{name}:{line} {why}");
            }
        }

        Ok(shown)
    }
}

/// `signature` without what a parameter list of several lines leaves in it, as `( int a, )`.
pub(crate) fn on_one_line(signature: &str) -> String {
    signature.replace("( ", "(").replace(", )", ")")
}

/// Whether `nameof(` stands before the name `before` ends at, which reads the name and runs nothing.
fn is_named_only(before: &[u8]) -> bool {
    let name = before.iter().rposition(|byte| !byte.is_ascii_alphanumeric() && !matches!(byte, b'_' | b'.'));

    name.is_some_and(|at| before[..=at].ends_with(b"nameof("))
}

/// Where each line of `source` starts that stands inside a string, whose whitespace is its value.
fn held_lines(file: &File, source: &[u8]) -> HashSet<usize> {
    let mut lexer = Lexer::sharp(Input::new(file.id, source), LexerSettings::default());
    let mut held = HashSet::default();
    while let Some(Ok(token)) = lexer.advance() {
        if token.kind == TokenKind::Whitespace {
            continue;
        }
        let start = token.start.offset as usize;
        held.extend(token.value.iter().enumerate().filter(|(_, byte)| **byte == b'\n').map(|(at, _)| start + at + 1));
    }

    held
}
