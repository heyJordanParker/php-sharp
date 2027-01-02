//! `sharp trace <symbol>...`: the code a call of a method runs, each method it reaches whole, and nothing else of their
//! files.

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::artifacts::CallTarget;
use mago_analyzer::reach::called_by_the_library;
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
use mago_span::Position;
use mago_span::Span;
use mago_syntax::dialect::Dialect;
use mago_word::Word;
use mago_word::word;

use crate::commands::graph::bound;
use crate::commands::graph::heard_by;
use crate::commands::graph::is_own;
use crate::commands::graph::is_test;
use crate::commands::read::declaration;
use crate::commands::show::Declaration;
use crate::commands::show::Use;
use crate::commands::show::What;
use crate::commands::show::analyzed;
use crate::commands::show::declaration_at;
use crate::commands::show::dotted;
use crate::commands::show::name_offset;
use crate::commands::show::named;
use crate::commands::show::used_at;
use crate::commands::show::uses;
use crate::commands::show::words;
use crate::config::Configuration;
use crate::error::Error;

/// The interface of a value its owner disposes, spec section 2.
const DISPOSABLE: &str = "Sharp\\Disposable";

/// The methods that run when a class is made, and when its statics are first used.
const CONSTRUCTORS: [&[u8]; 2] = [b"__construct", b"#statics"];

/// How many characters a page takes, which an agent's shell returns whole.
const LIMIT: usize = 28_000;

/// The most places of a text an answer starts from.
const PLACES: usize = 8;

/// The most callers an answer names.
const CALLERS: usize = 8;

/// The part of an answer kept for the lines at its end, as one in this many of its characters.
const END_SHARE: usize = 8;

/// The most names of a list that says what an answer leaves out.
const SKIPPED: usize = 12;

/// The most names of a list of calls an answer doesn't follow to their end.
const LEFT: usize = 30;

/// The most methods of one name an answer prints for a name that names no single one.
const NAMESAKES: usize = 3;

/// A method called, or a class made, in more files than this is a helper of the whole project, unless the project is so
/// large that more than one in [`HELPER_SHARE`] of its files have to use it.
const HELPER_FILES: usize = 12;
const HELPER_SHARE: usize = 40;

/// Print the code a call of a method runs.
#[derive(Parser, Debug)]
#[command(
    name = "trace",
    about = "Print the code a call of a method runs.",
    long_about = "Print every method of the project that a call of the given one can run, whole, with its line numbers, \
                  under the fields and constructor of its class. Calls are followed as the compiler resolves them: into \
                  the class a module binds, into each override, and into the listeners of an event. What is left out is \
                  named.\n\n\
                  A symbol is a class and a method, as `Checkout.pay`, and the class may inherit the method. A class is each \
                  of its methods. Where a call can run several classes, one that a symbol names is the one that runs, as \
                  `StripePayments` in `sharp trace Checkout.pay StripePayments.charge`.\n\n\
                  A text that is no name, as a route's path or an error's message, stands for the methods it leads to, as \
                  in `sharp trace \"/orders/{id}\"`. A file and a line, as `app/Shop/Checkout.sharp:12` in an error, stand for the \
                  method there."
)]
pub struct TraceCommand {
    /// The names of methods, functions or classes, a file and a line, or a text of the code. With none, the code the app starts at, each `main` of the project.
    #[arg(value_name = "SYMBOL")]
    pub symbols: Vec<String>,

    /// How many characters a page takes at most. The nearest calls are on the first page.
    #[arg(long, value_name = "N", default_value_t = LIMIT)]
    pub limit: usize,

    /// The page to print, when the code takes more than one.
    #[arg(long, value_name = "N", default_value = "1", value_parser = clap::value_parser!(u32).range(1..))]
    pub page: u32,
}

impl TraceCommand {
    /// Prints the code that runs from the symbols, together. It writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project, or of reading a file.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let server = analyzed(configuration, color_choice)?;

        let mut exit = ExitCode::SUCCESS;
        let mut starting: Vec<Declaration> = Vec::new();
        if self.symbols.is_empty() {
            starting = mains(&server);
            if starting.is_empty() {
                eprintln!("error: no class of the project has a `main`. Name a method, as `sharp trace Checkout.pay`.");
            }
        }
        let namespaces = self.namespaces(&server);
        let mut registered: Vec<Registration> = Vec::new();
        for symbol in &self.symbols {
            let (mut starts, mut refused) = starts(&server, symbol, &namespaces);
            if let Some(declaration) = at_line(&server, symbol) {
                (starts, refused) = (vec![declaration], None);
            } else if is_text(&server, symbol) {
                let places = places_of(&server, symbol);
                if places.len() > PLACES {
                    let places: Vec<String> = places.iter().map(|place| place.shown()).collect();
                    refused = Some(format!("{} places use `{symbol}`: {}.", places.len(), first_of(&places, LEFT)));
                } else if !places.is_empty() {
                    refused = None;
                    starts.clear();
                    for place in places {
                        match Registration::at(&server, symbol, &place) {
                            Some(registration) => registered.push(registration),
                            None => starts.extend(declaration_at(&server, place.used.file, place.used.at)),
                        }
                    }
                }
            }
            if let Some(refused) = refused {
                eprintln!("error: {refused}");
                if starts.is_empty() {
                    exit = ExitCode::FAILURE;
                }
            }
            for declaration in starts {
                if starting.iter().all(|known| known.name != declaration.name) {
                    starting.push(declaration);
                }
            }
        }

        if starting.is_empty() && registered.is_empty() {
            let mains: Vec<String> = mains(&server).into_iter().map(|main| main.name).collect();
            if !mains.is_empty() && self.symbols.iter().all(|symbol| named(&server, symbol).is_empty()) {
                eprintln!("The project starts at {}.", first_of(&mains, NAMESAKES));
            }

            return Ok(ExitCode::FAILURE);
        }

        let mut trace =
            Trace::of(&server, self.symbols.iter().filter_map(|symbol| class_in(&server, symbol)).collect());
        let mut shown = String::new();
        for registration in &registered {
            trace.register(registration);
            let _ = writeln!(shown, "# {}", registration.shown);
        }
        for declaration in &starting {
            trace.start(declaration);
            let callers: Vec<String> = uses(&server, declaration)
                .uses
                .iter()
                .filter(|used| !is_test(&used.path) && !used.within.is_empty())
                .map(|used| format!("{} ({}:{})", used.within, used.path, used.line))
                .collect();
            let _ = write!(shown, "# {}", declaration.name);
            if !callers.is_empty() {
                let _ = write!(shown, ", called by {}", first_of(&callers, CALLERS));
            }
            shown.push('\n');
        }
        trace.follow(self.limit.saturating_sub(shown.len() + self.limit / END_SHARE));
        let page = self.page as usize;
        if page > trace.pages.len() {
            eprintln!("error: the code takes {} pages.", trace.pages.len());

            return Ok(ExitCode::FAILURE);
        }
        if page > 1 {
            shown = format!("# Page {page} of {}\n", trace.pages.len());
        }
        trace.write(page - 1, &mut shown)?;
        if page == 1 && trace.pages.len() > 1 {
            let count = trace.pages.len();
            let last = if count > 2 { format!(" to `--page {count}`") } else { String::new() };
            let _ = writeln!(
                shown,
                "Page 1 of {count}, the nearest calls first. To read on, run {}{last}{}.",
                self.command(2),
                if count > 2 { " together" } else { "" }
            );
        }
        print!("{shown}");
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(exit)
    }

    /// The command that prints the page `page` of this trace.
    fn command(&self, page: usize) -> String {
        let mut command = "`sharp trace".to_owned();
        for symbol in &self.symbols {
            let is_plain =
                symbol.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'/'));
            let quoted = if is_plain { symbol.clone() } else { format!("'{}'", symbol.replace('\'', r"'\''")) };
            let _ = write!(command, " {quoted}");
        }
        if self.limit != LIMIT {
            let _ = write!(command, " --limit {}", self.limit);
        }

        format!("{command} --page {page}`")
    }

    /// The namespaces that settle a symbol several declarations end in: those of the symbols that name one declaration,
    /// and the one namespace that holds a declaration of every other symbol.
    fn namespaces(&self, server: &Server) -> HashSet<String> {
        let mut settled: HashSet<String> = HashSet::default();
        let mut shared: Option<HashSet<String>> = None;
        for symbol in &self.symbols {
            if let Ok(declaration) = declaration(server, symbol) {
                settled.extend(namespace_of(server, &declaration));

                continue;
            }
            let held: HashSet<String> =
                named(server, symbol).iter().filter_map(|declaration| namespace_of(server, declaration)).collect();
            if held.is_empty() {
                continue;
            }
            shared = Some(match shared {
                Some(shared) => shared.intersection(&held).cloned().collect(),
                None => held,
            });
        }
        if let Some(shared) = shared.filter(|shared| shared.len() == 1) {
            settled.extend(shared);
        }

        settled
    }
}

/// The `main` of each class of the project, which an app starts at, in order of their names.
fn mains(server: &Server) -> Vec<Declaration> {
    let mut mains: Vec<Declaration> = named(server, "main");
    mains.retain(|main| match main.what {
        What::Callee(FunctionLikeIdentifier::Method(class, _)) => {
            server.codebase().get_class_like(class).is_some_and(|class| is_printed(server, class))
        }
        _ => false,
    });

    mains
}

/// The class `symbol` names, alone or before a method, whether or not the class has the method.
fn class_in(server: &Server, symbol: &str) -> Option<Word> {
    let class = |name: &str| match declaration(server, name).ok()?.what {
        What::Class(class) => Some(class),
        _ => None,
    };

    class(symbol).or_else(|| class(symbol.rsplit_once('.')?.0))
}

/// The namespace of the class `declaration` is or is a member of.
fn namespace_of(server: &Server, declaration: &Declaration) -> Option<String> {
    let class = match declaration.what {
        What::Class(class) | What::Member { class, .. } | What::Callee(FunctionLikeIdentifier::Method(class, _)) => {
            class
        }
        What::Callee(_) => return None,
    };
    let class = dotted(server.codebase().get_class_like(class)?.original_name.as_bytes());

    Some(class.rsplit_once('.')?.0.to_owned())
}

/// What `symbol` names, a method its class inherits too. Of several declarations that end in it, it is the one in a
/// namespace of `namespaces`. When it names nothing, or several things, why, and each method of
/// the project that has its last name when there are few.
fn starts(server: &Server, symbol: &str, namespaces: &HashSet<String>) -> (Vec<Declaration>, Option<String>) {
    let refused = match declaration(server, symbol) {
        Ok(declaration) => return (vec![declaration], None),
        Err(refused) => refused,
    };
    let mut beside = named(server, symbol);
    beside.retain(|declaration| namespace_of(server, declaration).is_some_and(|within| namespaces.contains(&within)));
    if beside.len() == 1 {
        return (beside, None);
    }
    if let Some(inherited) = inherited(server, symbol) {
        return (vec![inherited], None);
    }
    let last = symbol.rsplit('.').next().unwrap_or(symbol);
    let mut namesakes = named(server, last);
    namesakes.retain(|declaration| {
        matches!(declaration.what, What::Callee(_))
            && is_own(server, declaration.span)
            && server
                .database()
                .get(&declaration.span.file_id)
                .is_ok_and(|file| !is_test(&String::from_utf8_lossy(&file.name)))
    });
    if namesakes.len() > NAMESAKES {
        let names: Vec<String> = namesakes.iter().map(|declaration| declaration.name.clone()).collect();

        return (Vec::new(), Some(format!("{refused} `{last}` is a method of {}.", first_of(&names, LEFT))));
    }

    (namesakes, Some(refused))
}

/// The declaration whose code holds the line `symbol` names, as `app/Shop/Checkout.sharp:12` in an error does. The path
/// may be absolute.
fn at_line(server: &Server, symbol: &str) -> Option<Declaration> {
    let (path, line) = symbol.rsplit_once(':')?;
    let line: u32 = line.parse().ok()?;
    let file = server.database().files().filter(|file| file.file_type == FileType::Host).find(|file| {
        let name = String::from_utf8_lossy(&file.name);

        path.strip_suffix(&*name).is_some_and(|before| before.is_empty() || before.ends_with('/'))
    })?;
    let source = file.sharp_source();
    let mut start = 0;
    for text in source.split_inclusive(|byte| *byte == b'\n') {
        let at = u32::try_from(start + text.len() - text.trim_ascii_start().len()).ok()?;
        if file.line_number(file.contents_offset(at, false)) + 1 == line && !text.trim_ascii().is_empty() {
            return declaration_at(server, file.id, at);
        }
        start += text.len();
    }

    None
}

/// Whether `symbol` may be a text an agent read, as a route's path or an error's message, since nothing of the project
/// has its last name.
fn is_text(server: &Server, symbol: &str) -> bool {
    named(server, symbol.rsplit('.').next().unwrap_or(symbol))
        .iter()
        .all(|declaration| !is_own(server, declaration.span))
}

/// The strings that hold the path of a route which serves `path`, as `"/orders/{id}"` serves `/orders/7`.
fn route_of(path: &str) -> Option<String> {
    let path = path.split('?').next().unwrap_or(path).strip_prefix('/')?;
    let parts: Vec<String> =
        path.split('/').map(|part| format!(r"/(?:{}|\{{[^}}/]+\}})", regex::escape(part))).collect();

    Some(format!("\"{}\"", parts.concat()))
}

/// A place of the project that uses a text.
struct Place {
    /// Where the text is written, as `app/Paths.sharp:12`.
    written: String,
    used: Use,
}

impl Place {
    fn shown(&self) -> String {
        let used = format!("{} ({}:{})", self.used.within, self.used.path, self.used.line);

        used.trim_start().to_owned()
    }
}

/// Each place of the project that uses `text`: where a method writes it, or, when a field or a constant holds it, where
/// the code reads that one. A string that is the whole text goes before one that holds it.
fn places_of(server: &Server, text: &str) -> Vec<Place> {
    let written = places_matching(server, &regex::escape(text));
    match route_of(text) {
        Some(route) if written.is_empty() => places_matching(server, &route),
        _ => written,
    }
}

/// Each place of the project that uses a text `pattern` matches, as [`places_of`] says.
fn places_matching(server: &Server, pattern: &str) -> Vec<Place> {
    let Ok(pattern) = regex::bytes::Regex::new(pattern) else {
        return Vec::new();
    };
    let mut files: Vec<Arc<File>> = server
        .database()
        .files()
        .filter(|file| file.file_type == FileType::Host && !is_test(&String::from_utf8_lossy(&file.name)))
        .collect();
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let mut whole: Vec<(Arc<File>, u32)> = Vec::new();
    let mut within: Vec<(Arc<File>, u32)> = Vec::new();
    for file in files {
        let source = file.sharp_source();
        for (at, end) in pattern.find_iter(source).map(|found| (found.start(), found.end())) {
            let quoted = |byte: Option<&u8>| byte.is_some_and(|byte| matches!(byte, b'"' | b'\'' | b'`'));
            let is_whole = at > 0 && quoted(source.get(at - 1)) && quoted(source.get(end));
            let found = if is_whole { &mut whole } else { &mut within };
            found.extend(u32::try_from(at).ok().map(|at| (Arc::clone(&file), at)));
        }
    }

    let mut places: Vec<Place> = Vec::new();
    for (file, at) in if whole.is_empty() { within } else { whole } {
        let Some(holder) = declaration_at(server, file.id, at) else {
            continue;
        };
        let here = used_at(server, &file, at);
        let written = format!("{}:{}", here.path, here.line);
        let mut used: Vec<Use> = match holder.what {
            What::Member { .. } => uses(server, &holder).uses.into_iter().filter(|used| !is_test(&used.path)).collect(),
            What::Callee(_) | What::Class(_) => Vec::new(),
        };
        if used.is_empty() {
            used.push(here);
        }
        places.extend(used.into_iter().map(|used| Place { written: written.clone(), used }));
    }

    places
}

/// A call that is given a text and the method or the lambda to run for it, as `.get(Paths.order, this.order)` is for a
/// route's path, with each call around it that is given a method too, as a group's is.
struct Registration {
    shown: String,
    file: FileId,
    /// The code of those calls, without the calls beside them.
    spans: Vec<Span>,
    /// What those calls run.
    callees: Vec<(Word, Word)>,
    holder: Option<Word>,
}

impl Registration {
    fn at(server: &Server, text: &str, place: &Place) -> Option<Self> {
        let used = &place.used;
        let file = server.database().get(&used.file).ok()?;
        let source = file.sharp_source();
        // Each call with parentheses, by where its arguments start and end.
        let calls: Vec<(u32, u32, &[CallTarget])> = server
            .call_targets(used.file)
            .filter(|((_, end), _)| source[..*end as usize].ends_with(b")"))
            .map(|((start, end), targets)| (name_offset(source, start, end) + 1, end, targets))
            .collect();
        let values: Vec<u32> = server
            .call_targets(used.file)
            .filter(|((start, _), targets)| {
                targets.iter().any(|target| {
                    matches!(target, CallTarget::Member { class, member }
                        if is_method_value(server, *class, *member, &source[..*start as usize]))
                })
            })
            .map(|((start, _), _)| start)
            .collect();
        let holds = |call: &(u32, u32, &[CallTarget]), at: u32| call.0 <= at && at < call.1;
        let mut around: Vec<&(u32, u32, &[CallTarget])> = calls.iter().filter(|call| holds(call, used.at)).collect();
        around.sort_unstable_by_key(|(start, end, _)| end - start);
        // A lambda's code is no argument of the call that is given the lambda.
        let innermost = *around.first()?;
        if source[innermost.0 as usize..used.at as usize].windows(2).any(|pair| pair == b"=>") {
            return None;
        }

        let lambda = regex::bytes::Regex::new(r"^[^,()]*,\s*(?:async\s+)?(?:\([^()]*\)|\w+)\s*=>").ok()?;
        let mut is_given = lambda.is_match(&source[used.at as usize..innermost.1 as usize]);
        let (mut spans, mut callees) = (Vec::new(), Vec::new());
        for call in around {
            let beside: Vec<_> = calls
                .iter()
                .filter(|other| other.0 > call.0 && other.1 <= call.1 && (other.0, other.1) != (call.0, call.1))
                .filter(|_| (call.0, call.1) != (innermost.0, innermost.1))
                .collect();
            let given =
                values.iter().any(|value| holds(call, *value) && !beside.iter().any(|call| holds(call, *value)));
            if !given && (call.0, call.1) != (innermost.0, innermost.1) {
                continue;
            }
            is_given |= given;
            let line = source[..call.0 as usize].iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
            let mut from = u32::try_from(line).ok()?;
            let mut held: Vec<(u32, u32)> = beside.iter().map(|other| (other.0, other.1)).collect();
            held.sort_unstable();
            for (start, end) in held.into_iter().chain([(call.1, call.1)]) {
                if from < start {
                    spans.push(Span::new(used.file, Position::new(from), Position::new(start)));
                }
                from = from.max(end);
            }
            callees.extend(call.2.iter().filter_map(|target| match target {
                CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. } => {
                    Some((*class, *method))
                }
                _ => None,
            }));
        }
        let holder = match declaration_at(server, used.file, used.at)?.what {
            What::Callee(FunctionLikeIdentifier::Method(class, _)) => Some(class),
            _ => None,
        };

        is_given.then(|| Self {
            shown: format!("\"{text}\" ({}), used in {}", place.written, place.shown()),
            file: used.file,
            spans,
            callees,
            holder,
        })
    }
}

/// The method `symbol` names on a class that inherits it, as `RedisLocks.run` is `Locks.run`.
fn inherited(server: &Server, symbol: &str) -> Option<Declaration> {
    let codebase = server.codebase();
    let (_, method) = symbol.rsplit_once('.')?;
    let class = class_in(server, symbol)?;
    let declared = codebase.get_declaring_method(class, word(method))?;
    let parents = codebase.get_class_like(class)?;
    let parent = parents.all_parent_classes.iter().chain(&parents.all_parent_interfaces).find(|parent| {
        codebase.get_method(**parent, word(method)).is_some_and(|method| method.span == declared.span)
    })?;
    let name = format!("{}.{method}", dotted(codebase.get_class_like(*parent)?.original_name.as_bytes()));

    declaration(server, &name).ok()
}

/// One part of the project a call runs.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// The method of the class, or the function when the class is empty.
    Method(Word, Word),
    /// What a class writes outside its methods and shared fields, as the fields of its objects, and its constructors.
    Class(Word),
    /// A static field or a constant of the class, which is printed where the code reads it.
    Shared(Word, Word),
}

impl Part {
    fn class(self) -> Word {
        match self {
            Self::Method(class, _) | Self::Class(class) | Self::Shared(class, _) => class,
        }
    }
}

/// A file's calls and names, read once.
struct Written {
    file: Arc<File>,
    calls: Vec<(u32, Vec<CallTarget>)>,
    names: Vec<(u32, Word)>,
}

/// One page of the code.
#[derive(Default)]
struct Page {
    /// The files to print, in the order the calls reach them.
    order: Vec<FileId>,
    printed: HashMap<FileId, Vec<Span>>,
    /// How many characters the printed code takes.
    size: usize,
    /// The parts that are past its end, with how many calls from one class to another away they are.
    left: Vec<(Part, usize)>,
    /// The helpers the printed code calls.
    helped: Vec<Part>,
    /// Each call on a value whose type is unknown.
    unknown: Vec<String>,
    /// Each call of a function a property holds.
    held: Vec<String>,
    /// The printed methods of plain PHP files, where a string can name what a call runs.
    plain: Vec<Part>,
}

/// The parts of the project some calls run, the nearest first.
struct Trace<'s> {
    server: &'s Server,
    heard_by: Vec<(String, Word, String)>,
    /// The classes the symbols name, each of which runs wherever it is one of several that can.
    given: HashSet<Word>,
    /// The classes that override or implement each method, by the class and the method they do it for.
    overriders: HashMap<(Word, Word), Vec<Word>>,
    files: HashMap<FileId, Written>,
    /// The parts to print next, by how many calls from one class to another away they are.
    queue: BTreeMap<usize, VecDeque<Part>>,
    seen: HashSet<Part>,
    /// How many such calls away the part is that is being followed, and its class.
    distance: usize,
    within: Option<Word>,
    helpers: Helpers,
    /// The last names several classes have.
    shared: HashSet<String>,
    /// The page that is being filled, and the ones before it.
    page: Page,
    pages: Vec<Page>,
    /// The classes the printed code names.
    named: Vec<Word>,
    /// Whether those of them that hold data alone are reached.
    is_data_reached: bool,
}

impl<'s> Trace<'s> {
    fn of(server: &'s Server, given: HashSet<Word>) -> Self {
        let codebase = server.codebase();
        let given = given.iter().filter_map(|class| codebase.get_class_like(*class)).map(|class| class.name).collect();
        let mut overriders: HashMap<(Word, Word), Vec<Word>> = HashMap::default();
        for class in server.codebase().class_likes.values().filter(|class| is_printed(server, class)) {
            for (method, overridden) in &class.overridden_method_ids {
                if !class.methods.contains(method) {
                    continue;
                }
                for id in overridden {
                    overriders.entry((id.get_class_name(), id.get_method_name())).or_default().push(class.name);
                }
            }
        }
        for classes in overriders.values_mut() {
            classes.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        }

        let (mut met, mut shared) = (HashSet::default(), HashSet::default());
        for class in server.codebase().class_likes.values().filter(|class| is_own(server, class.span)) {
            let name = last(class.original_name);
            if !met.insert(name.clone()) {
                shared.insert(name);
            }
        }

        Self {
            server,
            heard_by: heard_by(server),
            given,
            overriders,
            files: HashMap::default(),
            queue: BTreeMap::new(),
            seen: HashSet::default(),
            distance: 0,
            within: None,
            helpers: Helpers::of(server),
            shared,
            page: Page::default(),
            pages: Vec::new(),
            named: Vec::new(),
            is_data_reached: false,
        }
    }

    /// Reaches a part one step further away, or as far away as its caller when both are of one class.
    fn reach(&mut self, part: Part) {
        self.reach_at(part, self.distance + usize::from(self.within != Some(part.class())));
    }

    fn reach_at(&mut self, part: Part, distance: usize) {
        if self.seen.insert(part) {
            self.queue.entry(distance).or_default().push_back(part);
        }
    }

    /// Reaches what `declaration` names, a helper too.
    fn start(&mut self, declaration: &Declaration) {
        match declaration.what {
            What::Callee(FunctionLikeIdentifier::Method(class, method)) => self.call(class, method),
            What::Callee(FunctionLikeIdentifier::Function(function)) => self.reach(Part::Method(word(""), function)),
            What::Callee(FunctionLikeIdentifier::Closure(..)) => {}
            What::Member { class, member } if self.is_shared(class, member) => self.reach(Part::Shared(class, member)),
            What::Class(class) | What::Member { class, .. } => self.whole_class(class),
        }
    }

    /// Prints the calls of `registration`, and reaches what they run and what they are given.
    fn register(&mut self, registration: &Registration) {
        let file = registration.file;
        self.load(file);
        let Some(written) = self.files.get(&file) else {
            return;
        };
        let header = if self.page.printed.contains_key(&file) { 0 } else { written.file.name.len() + 9 };
        self.page.size += header + registration.spans.iter().map(|span| span.length() as usize + 6).sum::<usize>();
        if header > 0 {
            self.page.order.push(file);
        }
        self.page.printed.entry(file).or_default().extend(&registration.spans);
        self.within = registration.holder;
        if let Some(holder) = registration.holder {
            self.reach(Part::Class(holder));
        }
        self.scan(file, &registration.spans);
        for (class, method) in &registration.callees {
            self.call(*class, *method);
        }
    }

    /// Reaches the method a call names, and each one that can run in its place: those of the classes the symbols name
    /// or a module binds the class to, or else every override.
    fn call(&mut self, class: Word, method: Word) {
        let codebase = self.server.codebase();
        let Some(class) = codebase.get_class_like(class).map(|class| class.name) else {
            return;
        };
        self.reach(Part::Method(class, method));
        let Some(mut overriders) = self.overriders.get(&(class, method)).cloned() else {
            return;
        };
        let bound: HashSet<Word> = bound(self.server, class, |module| module.kind != ModuleKind::Test)
            .into_iter()
            .filter_map(|class| codebase.get_class_like(class).map(|class| class.name))
            .collect();
        for chosen in [&self.given, &bound] {
            if overriders.iter().any(|class| chosen.contains(class)) {
                overriders.retain(|class| chosen.contains(class));
            }
        }
        // Which of several runs is not known, so each is a step further away than the one that is.
        let further = usize::from(overriders.len() > 1);
        for class in overriders {
            self.reach_at(Part::Method(class, method), self.distance + 1 + further);
        }
    }

    fn whole_class(&mut self, class: Word) {
        let codebase = self.server.codebase();
        let Some(class) = codebase.get_class_like(class) else {
            return;
        };
        self.reach(Part::Class(class.name));
        let mut methods: Vec<(u32, Word)> = class
            .methods
            .iter()
            .filter_map(|method| Some((codebase.get_method(class.name, *method)?.span.start.offset, *method)))
            .collect();
        methods.sort_unstable_by_key(|(start, _)| *start);
        for (_, method) in methods {
            self.call(class.name, method);
        }
        for (field, _) in self.shared_fields(class) {
            self.reach(Part::Shared(class.name, field));
        }
    }

    /// Fills pages of at most `limit` characters until they hold the code every call runs.
    fn follow(&mut self, limit: usize) {
        loop {
            let is_whole = self.fill(limit);
            let page = std::mem::take(&mut self.page);
            for (part, distance) in &page.left {
                self.queue.entry(*distance).or_default().push_back(*part);
            }
            self.pages.push(page);
            if is_whole {
                return;
            }
        }
    }

    /// Prints the code the next calls run on one page, and after all of the code the data it names. Gives whether nothing
    /// is left for another page.
    fn fill(&mut self, limit: usize) -> bool {
        self.follow_calls(limit);
        loop {
            let reached = self.seen.len();
            self.end_scope();
            self.reach_library_calls();
            self.follow_calls(limit);
            if self.seen.len() == reached {
                break;
            }
        }
        if self.page.left.is_empty() && !self.is_data_reached {
            self.is_data_reached = true;
            self.reach_data();
            self.follow_calls(limit);
        }

        self.print_bindings(limit) && self.page.left.is_empty()
    }

    /// Reaches each class the printed code names that has no method, which holds data alone, as the fields of a row or the
    /// paths of the routes.
    fn reach_data(&mut self) {
        for name in self.named.clone() {
            if let Some(class) = self.server.codebase().get_class_like(name)
                && self.methods(class).is_empty()
            {
                self.reach_at(Part::Class(class.name), self.distance);
            }
        }
    }

    /// Reaches the `dispose` the container runs on each service it keeps for the printed code, when the scope or the
    /// app that holds it ends.
    fn end_scope(&mut self) {
        let codebase = self.server.codebase();
        let dispose = word("dispose");
        for (_, binding) in self.bindings() {
            let Some(service) = binding.service.type_union.get_single_named_object() else {
                continue;
            };
            let Some(service) = codebase.get_class_like(service.name) else {
                continue;
            };
            if binding.lifetime == Lifetime::Transient {
                continue;
            }
            for class in bound(self.server, service.name, |module| module.kind != ModuleKind::Test) {
                if codebase.class_implements(class, word(DISPOSABLE)) {
                    self.call(codebase.get_declaring_method_class(class, dispose).unwrap_or(class), dispose);
                }
            }
        }
    }

    /// Reaches the methods the standard library may run on the values of each printed class, as the `hash` a `Map` keys
    /// them by.
    fn reach_library_calls(&mut self) {
        let codebase = self.server.codebase();
        let mut classes: Vec<&ClassLikeMetadata> = self
            .seen
            .iter()
            .filter_map(|part| match part {
                Part::Class(class) => codebase.get_class_like(*class),
                Part::Method(..) | Part::Shared(..) => None,
            })
            .filter(|class| is_printed(self.server, class))
            .collect();
        classes.sort_unstable_by_key(|class| (class.span.file_id, class.span.start.offset));
        for class in classes {
            for method in &class.methods {
                if called_by_the_library(codebase, class, *method) {
                    self.reach(Part::Method(class.name, *method));
                }
            }
        }
    }

    /// Prints the line of each module that says how a class the printed code is or names is built, and how long it is
    /// kept. Gives whether they all fit.
    fn print_bindings(&mut self, limit: usize) -> bool {
        for (file, binding) in self.bindings() {
            let Ok(read) = self.server.database().get(&file) else {
                continue;
            };
            let header = if self.page.printed.contains_key(&file) { 0 } else { read.name.len() + 9 };
            let size = binding.span.length() as usize + 6 + header;
            if self.is_on_a_page(file, binding.span) {
                continue;
            }
            if self.page.size > 0 && self.page.size + size > limit {
                return false;
            }
            self.page.size += size;
            if header > 0 {
                self.page.order.push(file);
            }
            self.page.printed.entry(file).or_default().push(binding.span);
        }

        true
    }

    /// Each binding of the project's modules that builds a class the printed code is or names, with its file.
    fn bindings(&self) -> Vec<(FileId, &'s BindingMetadata)> {
        let codebase = self.server.codebase();
        let key = |name: Word| codebase.get_class_like(name).map(|class| class.name);
        let met: HashSet<Word> =
            self.named.iter().filter_map(|name| key(*name)).chain(self.seen.iter().map(|part| part.class())).collect();

        codebase
            .modules
            .iter()
            .filter(|module| module.kind != ModuleKind::Test && is_own(self.server, module.span))
            .filter(|module| {
                let file = self.server.database().get(&module.span.file_id);

                file.is_ok_and(|file| !is_test(&String::from_utf8_lossy(&file.name)))
            })
            .flat_map(|module| module.bindings.iter().map(|binding| (module.span.file_id, binding)))
            .filter(|(_, binding)| {
                let service = binding.service.type_union.get_single_named_object().and_then(|named| key(named.name));

                service.is_some_and(|service| met.contains(&service))
            })
            .collect()
    }

    /// Follows every call, the nearest first. Once a part doesn't fit in the answer, none that is further away is printed.
    fn follow_calls(&mut self, limit: usize) {
        let mut furthest = usize::MAX;
        while let Some((part, distance)) = self.next() {
            let Some((file, spans, size)) = self.code_of(part) else {
                continue;
            };
            if distance > furthest || (self.page.size > 0 && self.page.size + size > limit) {
                furthest = furthest.min(distance);
                self.page.left.push((part, distance));

                continue;
            }
            self.distance = distance;
            self.print(part, file, &spans, size);
        }
    }

    /// The file and the places of the code of `part`, and how many characters it prints as, or none when it is a
    /// library's.
    fn code_of(&mut self, part: Part) -> Option<(FileId, Vec<Span>, usize)> {
        let spans = self.spans(part);
        let file = spans.first()?.file_id;
        self.load(file);
        let written = self.files.get(&file)?;
        let source = written.file.sharp_source();
        // Each line prints after its number and a tab, which take about six characters.
        let code: usize = spans
            .iter()
            .flat_map(|span| source[span.start.offset as usize..span.end.offset as usize].split(|byte| *byte == b'\n'))
            .filter(|line| !line.trim_ascii().is_empty())
            .map(|line| line.len() + 6)
            .sum();
        let header = if self.page.printed.contains_key(&file) { 0 } else { written.file.name.len() + 9 };

        Some((file, spans, code + header + self.left_out_size(part)))
    }

    /// Adds the code of `part` to the answer, and reaches what it calls.
    fn print(&mut self, part: Part, file: FileId, spans: &[Span], size: usize) {
        self.page.size += size;
        let class = part.class();
        self.within = Some(class);
        if !self.page.printed.contains_key(&file) {
            self.page.order.push(file);
        }
        self.page.printed.entry(file).or_default().extend(spans);
        if !class.is_empty() {
            self.reach(Part::Class(class));
        }
        self.scan(file, spans);
        if matches!(part, Part::Method(..)) && self.is_plain(file) {
            self.page.plain.push(part);
        }
    }

    fn is_plain(&self, file: FileId) -> bool {
        self.files.get(&file).is_some_and(|written| !Dialect::of(&written.file).is_sharp())
    }

    /// How many characters the line takes that names the methods of a class that are left out.
    fn left_out_size(&self, part: Part) -> usize {
        let Part::Class(class) = part else {
            return 0;
        };
        let methods = self.server.codebase().get_class_like(class).map(|class| self.methods(class)).unwrap_or_default();

        methods.iter().take(SKIPPED).map(|(name, _)| name.len() + 2).sum::<usize>() + 30
    }

    /// Takes the nearest part to print, with how many calls away it is.
    fn next(&mut self) -> Option<(Part, usize)> {
        loop {
            let mut nearest = self.queue.first_entry()?;
            let distance = *nearest.key();
            if let Some(part) = nearest.get_mut().pop_front() {
                return Some((part, distance));
            }
            nearest.remove();
        }
    }

    /// The code of `part` the project writes, or none when it is a library's.
    fn spans(&self, part: Part) -> Vec<Span> {
        let codebase = self.server.codebase();
        let class = codebase.get_class_like(part.class());
        if class.is_some_and(|class| !is_printed(self.server, class)) {
            return Vec::new();
        }

        match (part, class) {
            (Part::Method(_, function), None) => codebase
                .get_function(function)
                .map(|function| function.span)
                .filter(|span| is_own(self.server, *span))
                .into_iter()
                .collect(),
            (Part::Method(_, method), Some(class)) => codebase
                .get_method(class.name, method)
                .filter(|method| is_written(class, method))
                .map(|method| self.with_comment(method.span))
                .into_iter()
                .collect(),
            (Part::Class(_), Some(class)) => {
                let mut apart: Vec<Span> =
                    self.methods(class).into_iter().chain(self.shared_fields(class)).map(|(_, span)| span).collect();
                apart.sort_unstable_by_key(|span| span.start.offset);

                self.outside(class.span, &apart)
            }
            (Part::Shared(_, field), Some(class)) => {
                self.shared_fields(class).into_iter().filter(|(name, _)| *name == field).map(|(_, span)| span).collect()
            }
            (Part::Class(_) | Part::Shared(..), None) => Vec::new(),
        }
    }

    /// Each method `class` writes but its constructors, with its place, in the order of the file.
    fn methods(&self, class: &ClassLikeMetadata) -> Vec<(Word, Span)> {
        let codebase = self.server.codebase();
        let mut methods: Vec<(Word, Span)> = class
            .methods
            .iter()
            .filter(|method| !CONSTRUCTORS.iter().any(|name| method.as_bytes().eq_ignore_ascii_case(name)))
            .filter_map(|method| codebase.get_method(class.name, *method))
            .filter(|method| is_written(class, method) && method.span.file_id == class.span.file_id)
            .map(|method| (method.original_name, self.with_comment(method.span)))
            .collect();
        methods.sort_unstable_by_key(|(_, span)| span.start.offset);

        methods
    }

    /// Each static field and constant `class` writes, with its lines, in the order of the file. One whose value makes an
    /// object of the project when the class is first used is no such field, because that runs without a read of it.
    fn shared_fields(&self, class: &ClassLikeMetadata) -> Vec<(Word, Span)> {
        let Ok(file) = self.server.database().get(&class.span.file_id) else {
            return Vec::new();
        };
        let source = file.sharp_source();
        let held = |span: &Span| {
            span.file_id == class.span.file_id
                && class.span.start.offset <= span.start.offset
                && span.end.offset <= class.span.end.offset
        };
        let codebase = self.server.codebase();
        let methods = class.methods.iter().filter_map(|method| codebase.get_method(class.name, *method));
        let written = class.properties.values().filter_map(|property| property.span.or(property.name_span));
        let constants = class.constants.iter().map(|(name, constant)| (*name, constant.span));
        // Where each member starts, from the first line of the comment above it.
        let mut starts: Vec<u32> = methods
            .map(|method| method.span)
            .chain(written)
            .chain(constants.clone().map(|(_, span)| span))
            .filter(held)
            .map(|span| self.with_comment(line_from(source, span)).start.offset)
            .chain([class.span.end.offset.saturating_sub(1)])
            .collect();
        starts.sort_unstable();

        let properties = class
            .properties
            .iter()
            .filter(|(name, property)| {
                property.flags.is_static() && class.declaring_property_ids.get(*name) == Some(&class.name)
            })
            .filter_map(|(name, property)| Some((*name, property.span.or(property.name_span)?)));
        let mut fields: Vec<(Word, Span)> = properties
            .chain(constants)
            .filter(|(_, span)| held(span))
            .map(|(name, span)| {
                // A field without accessors knows the place of its name alone, and ends where the next member starts.
                let next = starts.iter().find(|start| **start > span.start.offset).copied().unwrap_or(span.end.offset);
                let code = source[..next as usize].trim_ascii_end().len();
                let end = Position::new(u32::try_from(code).unwrap_or(next));

                (name, self.with_comment(line_from(source, Span { end, ..span })))
            })
            .filter(|(_, span)| {
                let value = &source[span.start.offset as usize..span.end.offset as usize];

                value.windows(2).any(|pair| pair == b"=>") || !self.runs_code(*span)
            })
            .collect();
        fields.sort_unstable_by_key(|(_, span)| span.start.offset);

        fields
    }

    /// Whether `member` is one of the [`Self::shared_fields`] of `class`.
    fn is_shared(&self, class: Word, member: Word) -> bool {
        let class = self.server.codebase().get_class_like(class).filter(|class| is_printed(self.server, class));

        class.is_some_and(|class| {
            (class.constants.contains_key(&member)
                || class.properties.get(&member).is_some_and(|property| property.flags.is_static()))
                && self.shared_fields(class).iter().any(|(name, _)| *name == member)
        })
    }

    /// Whether the code at `span` calls a method of the project or makes an object of one of its classes.
    fn runs_code(&self, span: Span) -> bool {
        let holds = |at: u32| span.start.offset <= at && at < span.end.offset;
        let codebase = self.server.codebase();
        let is_ours = |class: Word| codebase.get_class_like(class).is_some_and(|class| is_printed(self.server, class));
        let Ok(file) = self.server.database().get(&span.file_id) else {
            return false;
        };
        let source = file.sharp_source();
        let makes = self.server.resolved_names(span.file_id).iter().any(|(at, name)| {
            holds(*at) && source[..*at as usize].trim_ascii_end().ends_with(b"new") && is_ours(word(name.as_slice()))
        });
        let mut calls = self
            .server
            .call_targets(span.file_id)
            .filter(|((start, _), _)| holds(*start))
            .flat_map(|(_, targets)| targets);

        makes
            || calls.any(|target| match target {
                CallTarget::FunctionLike { callee, .. } | CallTarget::MagicMethod { callee, .. } => match callee {
                    FunctionLikeIdentifier::Method(class, _) => is_ours(*class),
                    FunctionLikeIdentifier::Function(function) => {
                        codebase.get_function(*function).is_some_and(|function| is_own(self.server, function.span))
                    }
                    FunctionLikeIdentifier::Closure(..) => false,
                },
                _ => false,
            })
    }

    /// `span` from the first line of the comment above it.
    fn with_comment(&self, span: Span) -> Span {
        let Ok(file) = self.server.database().get(&span.file_id) else {
            return span;
        };
        let source = file.sharp_source();
        let mut start = span.start.offset as usize;
        loop {
            let above = source[..start].trim_ascii_end();
            if above.ends_with(b"*/") {
                let Some(opened) = above.windows(2).rposition(|pair| pair == b"/*") else {
                    return span;
                };
                start = opened;

                continue;
            }
            let line = above.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
            if !above[line..].trim_ascii_start().starts_with(b"//") {
                return Span { start: Position::new(u32::try_from(start).unwrap_or(span.start.offset)), ..span };
            }
            start = line + above[line..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        }
    }

    /// The code of `whole` outside each of `held`, which are in order.
    fn outside(&self, whole: Span, held: &[Span]) -> Vec<Span> {
        let Ok(file) = self.server.database().get(&whole.file_id) else {
            return Vec::new();
        };
        let source = file.sharp_source();
        let ends = held.iter().map(|span| span.start.offset).chain([whole.end.offset]);
        let starts = [whole.start.offset].into_iter().chain(held.iter().map(|span| span.end.offset));

        starts
            .zip(ends)
            .filter_map(|(start, end)| {
                let between = source.get(start as usize..end as usize)?;
                let code = between.trim_ascii_start();
                let start = start + u32::try_from(between.len() - code.len()).ok()?;
                let end = start + u32::try_from(code.trim_ascii_end().len()).ok()?;

                (start < end).then(|| whole.subspan(start - whole.start.offset, end - whole.start.offset))
            })
            .collect()
    }

    fn load(&mut self, file: FileId) {
        if self.files.contains_key(&file) {
            return;
        }
        let Ok(read) = self.server.database().get(&file) else {
            return;
        };
        let calls = self.server.call_targets(file).map(|((start, _), targets)| (start, targets.to_vec())).collect();
        let names = self.server.resolved_names(file).iter().map(|(at, name)| (*at, word(name.as_slice()))).collect();
        self.files.insert(file, Written { file: read, calls, names });
    }

    /// Reaches what the code at `spans` of `file` calls and makes, in the order it is written.
    fn scan(&mut self, file: FileId, spans: &[Span]) {
        let Some(written) = self.files.get(&file) else {
            return;
        };
        let inside = |at: u32| spans.iter().any(|span| span.start.offset <= at && at < span.end.offset);
        let path = String::from_utf8_lossy(&written.file.name).into_owned();
        let source = written.file.sharp_source();
        let line_of = |at: u32| written.file.line_number(written.file.contents_offset(at, false)) + 1;

        let mut reached: Vec<(u32, Part)> = Vec::new();
        for (at, targets) in written.calls.iter().filter(|(at, _)| inside(*at)) {
            for target in targets {
                match target {
                    CallTarget::FunctionLike { callee, .. } | CallTarget::MagicMethod { callee, .. } => match callee {
                        FunctionLikeIdentifier::Method(class, method) => {
                            reached.push((*at, Part::Method(*class, *method)));
                        }
                        FunctionLikeIdentifier::Function(function) => {
                            reached.push((*at, Part::Method(word(""), *function)));
                        }
                        FunctionLikeIdentifier::Closure(..) => {}
                    },
                    CallTarget::Member { class, member } if self.is_shared(*class, *member) => {
                        reached.push((*at, Part::Shared(*class, *member)));
                    }
                    // A property that computes its value runs the code its class writes for it.
                    CallTarget::Member { class, member } if self.is_computed(*class, *member) => {
                        reached.push((*at, Part::Class(*class)));
                    }
                    // A method read as a value, as a route's handler, runs where the value is called.
                    CallTarget::Member { class, member }
                        if is_method_value(self.server, *class, *member, &source[..*at as usize]) =>
                    {
                        reached.push((*at, Part::Method(*class, *member)));
                    }
                    CallTarget::Unknown { member }
                        if source[*at as usize..]
                            .strip_prefix(member.as_bytes())
                            .is_some_and(|after| after.starts_with(b"(")) =>
                    {
                        self.page.unknown.push(format!("{} ({path}:{})", dotted(member.as_bytes()), line_of(*at)));
                    }
                    CallTarget::Property { property, .. } => {
                        let property = dotted(property.as_bytes());
                        self.page.held.push(format!("{} ({path}:{})", property.trim_start_matches('$'), line_of(*at)));
                    }
                    _ => {}
                }
            }
        }
        for (at, name) in written.names.iter().filter(|(at, _)| inside(*at)) {
            if source[..*at as usize].trim_ascii_end().ends_with(b"new") {
                reached.push((*at, Part::Class(*name)));
            } else if !self.named.contains(name) {
                self.named.push(*name);
            }
        }
        reached.sort_by_key(|(at, _)| *at);

        for (_, part) in reached {
            match part {
                Part::Method(class, method) if self.helpers.methods.contains(&(class, method)) => self.help(part),
                Part::Method(class, method) if !class.is_empty() => self.call(class, method),
                Part::Method(..) => self.reach(part),
                Part::Class(class) => self.make(class),
                // A field reads with the code that names it.
                Part::Shared(..) => self.reach_at(part, self.distance),
            }
        }
    }

    /// Whether the class `class` writes code for a read or a write of its property `property`.
    fn is_computed(&self, class: Word, property: Word) -> bool {
        self.server
            .codebase()
            .get_class_like(class)
            .and_then(|class| class.properties.get(&property))
            .is_some_and(|property| !property.hooks.is_empty())
    }

    /// Notes the helper `part` the printed code calls, unless its code is printed.
    fn help(&mut self, part: Part) {
        if !self.seen.contains(&part)
            && !self.all_pages().any(|page| page.helped.contains(&part))
            && !self.spans(part).is_empty()
        {
            self.page.helped.push(part);
        }
    }

    /// Reaches the class a `new` makes, and, when it is an event, the methods that hear it.
    fn make(&mut self, class: Word) {
        let Some(class) = self.server.codebase().get_class_like(class) else {
            return;
        };
        let part = Part::Class(class.name);
        if self.helpers.classes.contains(&last(class.original_name)) {
            self.help(part);

            return;
        }
        // A class with no method is the shape of the data its maker writes, so it reads with its maker.
        if self.methods(class).is_empty() {
            self.reach_at(part, self.distance);
        } else {
            self.reach(part);
        }
        let event = dotted(class.original_name.as_bytes());
        let heard: Vec<(Word, Word)> = self
            .heard_by
            .iter()
            .filter(|(heard, _, _)| *heard == event)
            .map(|(_, listener, method)| (*listener, word(method.as_str())))
            .collect();
        for (listener, method) in heard {
            self.call(listener, method);
        }
    }

    /// The name of a part, as `sharp trace` takes it, and where the name stands.
    fn named_at(&self, part: Part) -> Option<(String, Span)> {
        let codebase = self.server.codebase();
        let class = codebase.get_class_like(part.class());
        // A last name two classes have would name both.
        let class_name = |class: &ClassLikeMetadata| {
            let name = last(class.original_name);

            if self.shared.contains(&name) { dotted(class.original_name.as_bytes()) } else { name }
        };

        Some(match (part, class) {
            (Part::Method(_, method), Some(class)) => {
                let method = codebase.get_method(class.name, method)?;

                (format!("{}.{}", class_name(class), last(method.original_name)), method.name_span?)
            }
            (Part::Method(_, function), None) => {
                let function = codebase.get_function(function)?;

                (last(function.original_name), function.name_span?)
            }
            (Part::Class(_) | Part::Shared(..), class) => (class_name(class?), class?.name_span?),
        })
    }

    fn name_of(&self, part: Part) -> Option<String> {
        self.named_at(part).map(|(name, _)| name)
    }

    /// The name of a part and its place.
    fn place_of(&self, part: Part) -> Option<String> {
        let (name, span) = self.named_at(part)?;
        let file = self.server.database().get(&span.file_id).ok()?;
        let line = file.line_number(file.contents_offset(span.start.offset, false)) + 1;

        Some(format!("{name} ({}:{line})", String::from_utf8_lossy(&file.name)))
    }

    fn all_pages(&self) -> impl Iterator<Item = &Page> {
        self.pages.iter().chain([&self.page])
    }

    /// Whether a page holds code at `span` of `file`, as the whole of a method or its call that registers a route.
    fn is_on_a_page(&self, file: FileId, span: Span) -> bool {
        self.all_pages().any(|page| {
            page.printed.get(&file).is_some_and(|printed| {
                printed.iter().any(|code| span.start.offset <= code.start.offset && code.start.offset < span.end.offset)
            })
        })
    }

    /// The parts on the pages after `page`. A class by its name is all of its methods, so one that has any is left out
    /// beside the methods that are called.
    fn next_names(&self, page: &Page) -> Vec<String> {
        let names = |keep: &dyn Fn(Part) -> bool| {
            let left = page.left.iter().map(|(part, _)| *part).filter(|part| keep(*part));

            left.filter_map(|part| self.name_of(part)).collect::<Vec<_>>()
        };
        let methods = names(&|part| match part {
            Part::Method(..) => true,
            Part::Shared(..) => false,
            Part::Class(class) => {
                self.server.codebase().get_class_like(class).is_some_and(|class| self.methods(class).is_empty())
            }
        });

        if methods.is_empty() { names(&|_| true) } else { methods }
    }

    /// Whether the code on the pages calls no method that isn't on one.
    fn is_complete(&self) -> bool {
        self.pages.iter().all(|page| {
            page.helped.is_empty() && page.unknown.is_empty() && page.held.is_empty() && page.plain.is_empty()
        })
    }

    /// Writes each file's code on the page at `index`, then what the pages leave out.
    fn write(&self, index: usize, shown: &mut String) -> Result<(), Error> {
        let codebase = self.server.codebase();
        let page = &self.pages[index];
        let is_last = index + 1 == self.pages.len();
        for id in &page.order {
            let file = self.server.database().get(id)?;
            let _ = writeln!(shown, "=== {} ===", String::from_utf8_lossy(&file.name));

            let spans = &page.printed[id];
            let contents = String::from_utf8_lossy(file.contents());
            let contents: Vec<&str> = contents.lines().collect();
            let line_of = |offset: u32| file.line_number(file.contents_offset(offset, false));
            let mut lines: BTreeMap<u32, String> = BTreeMap::new();
            for span in spans {
                for line in line_of(span.start.offset)..=line_of(span.end.offset.saturating_sub(1)) {
                    if let Some(text) = contents.get(line as usize).filter(|text| !text.trim().is_empty()) {
                        lines.insert(line, format!("{}\t{text}\n", line + 1));
                    }
                }
            }
            for class in codebase.class_likes.values().filter(|class| class.span.file_id == *id) {
                // The engine reads data into a class through its `parse`, with no call of it in the code.
                let (readers, skipped): (Vec<String>, Vec<String>) = self
                    .methods(class)
                    .into_iter()
                    .filter(|(_, method)| !self.is_on_a_page(*id, *method))
                    .map(|(name, _)| dotted(name.as_bytes()))
                    .partition(|name| name == "parse");
                let unread: Vec<String> = self
                    .shared_fields(class)
                    .into_iter()
                    .filter(|(_, field)| !self.is_on_a_page(*id, *field))
                    .map(|(name, _)| dotted(name.as_bytes()).trim_start_matches('$').to_owned())
                    .collect();
                let (run, read) =
                    if self.is_complete() { ("not run", "not read") } else { ("not printed", "not printed") };
                for (why, left_out) in
                    [(read, unread), (run, skipped), ("run only where data is read into it", readers)]
                {
                    if !left_out.is_empty() {
                        let named = first_of(&left_out, SKIPPED);
                        lines
                            .entry(line_of(class.span.end.offset.saturating_sub(1)))
                            .and_modify(|text| *text = format!("  {why}: {named}\n{text}"));
                    }
                }
            }
            for text in lines.values() {
                shown.push_str(text);
            }
        }

        let _ = writeln!(shown, "===");
        if is_last && self.is_complete() {
            let code = match self.pages.len() {
                1 => "above".to_owned(),
                pages => format!("on these {pages} pages"),
            };
            let _ = writeln!(shown, "Complete: every method of the project the code {code} calls is printed.");
        }
        let names = |parts: &[Part]| parts.iter().filter_map(|part| self.name_of(*part)).collect::<Vec<_>>();
        let named: Vec<Part> = self
            .named
            .iter()
            .filter_map(|name| codebase.get_class_like(*name))
            .filter(|class| is_last && is_printed(self.server, class))
            .filter(|class| !self.seen.contains(&Part::Class(class.name)))
            .map(|class| Part::Class(class.name))
            .collect();
        let plain: Vec<String> = page.plain.iter().filter_map(|part| self.place_of(*part)).collect();
        for (why, names, most) in [
            ("Called too, on the next pages", self.next_names(page), LEFT),
            ("Called too, and helpers of the whole project", names(&page.helped), SKIPPED),
            ("Not followed, because its type is unknown", page.unknown.clone(), LEFT),
            ("Not followed, because a property holds the function", page.held.clone(), LEFT),
            ("Plain PHP, where a call by a name in a string is not followed", plain, SKIPPED),
            ("Named above", names(&named), SKIPPED),
        ] {
            if !names.is_empty() {
                let _ = writeln!(shown, "{why}: {}", first_of(&names, most));
            }
        }

        Ok(())
    }
}

/// The methods and classes so many files of the project use that they say little about any one of them.
struct Helpers {
    methods: HashSet<(Word, Word)>,
    /// The last part of each name `new` makes.
    classes: HashSet<String>,
}

impl Helpers {
    fn of(server: &Server) -> Self {
        let files: Vec<Arc<File>> = server
            .database()
            .files()
            .filter(|file| file.file_type == FileType::Host && !is_test(&String::from_utf8_lossy(&file.name)))
            .collect();
        let mut methods: HashMap<(Word, Word), usize> = HashMap::default();
        let mut classes: HashMap<String, usize> = HashMap::default();
        for file in &files {
            let called: HashSet<(Word, Word)> = server
                .call_targets(file.id)
                .flat_map(|(_, targets)| targets)
                .filter_map(|target| match target {
                    CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. } => {
                        Some((*class, *method))
                    }
                    _ => None,
                })
                .collect();
            for method in called {
                *methods.entry(method).or_default() += 1;
            }
            let source = file.sharp_source();
            let made: HashSet<String> = words(source, b"new")
                .map(|at| {
                    let name = source[at as usize + 3..].trim_ascii_start();
                    let end =
                        name.iter().position(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_' && *byte != b'.');

                    last(word(&name[..end.unwrap_or(name.len())]))
                })
                .collect();
            for class in made {
                *classes.entry(class).or_default() += 1;
            }
        }
        let most = HELPER_FILES.max(files.len() / HELPER_SHARE);

        Self {
            methods: methods.into_iter().filter(|(_, files)| *files > most).map(|(method, _)| method).collect(),
            classes: classes.into_iter().filter(|(_, files)| *files > most).map(|(class, _)| class).collect(),
        }
    }
}

/// `span` from the first code of its line.
fn line_from(source: &[u8], span: Span) -> Span {
    let line = source[..span.start.offset as usize].iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
    let start = line + source[line..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();

    Span { start: Position::new(u32::try_from(start).unwrap_or(span.start.offset)), ..span }
}

/// Whether `member` is a method of `class` that the code reads as a value, and no name a `nameof` writes. `before` is the
/// code before the member's name.
fn is_method_value(server: &Server, class: Word, member: Word, before: &[u8]) -> bool {
    let name = before.iter().rposition(|byte| !byte.is_ascii_alphanumeric() && !matches!(byte, b'_' | b'.'));

    server.codebase().get_method(class, member).is_some() && !name.is_some_and(|at| before[..=at].ends_with(b"nameof("))
}

/// The last part of a name, as `Order` of `App.Shop.Order`.
fn last(name: Word) -> String {
    dotted(name.as_bytes()).rsplit('.').next().unwrap_or_default().to_owned()
}

/// The first `most` of `names` as a list, and how many more there are.
fn first_of(names: &[String], most: usize) -> String {
    let listed = names[..names.len().min(most)].join(", ");
    if names.len() > most { format!("{listed} and {} more", names.len() - most) } else { listed }
}

/// Whether an answer prints the code of `class`, which is the project's own and no test's.
fn is_printed(server: &Server, class: &ClassLikeMetadata) -> bool {
    is_own(server, class.span)
        && server.database().get(&class.span.file_id).is_ok_and(|file| !is_test(&String::from_utf8_lossy(&file.name)))
}

/// Whether `class` writes `method` itself. What PHP# adds to a class, as its `parse`, stands where the class does.
fn is_written(class: &ClassLikeMetadata, method: &FunctionLikeMetadata) -> bool {
    method.name_span.is_some() && class.span != method.span
}
