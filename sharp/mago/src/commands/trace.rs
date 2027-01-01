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
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::module::ModuleKind;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_server::Server;
use mago_span::Position;
use mago_span::Span;
use mago_word::Word;
use mago_word::word;

use crate::commands::graph::bound;
use crate::commands::graph::heard_by;
use crate::commands::graph::is_own;
use crate::commands::graph::is_test;
use crate::commands::read::declaration;
use crate::commands::show::What;
use crate::commands::show::analyzed;
use crate::commands::show::counted;
use crate::commands::show::dotted;
use crate::commands::show::uses;
use crate::config::Configuration;
use crate::error::Error;

/// The most callers an answer names.
const CALLERS: usize = 20;

/// The most methods of a class an answer names as not run.
const SKIPPED: usize = 12;

/// Print the code a call of a method runs.
#[derive(Parser, Debug)]
#[command(
    name = "trace",
    about = "Print the code a call of a method runs.",
    long_about = "Print every method of the project that a call of the given one can run, whole, with its line numbers, \
                  under the fields and constructor of its class. Calls are followed as the compiler resolves them: into \
                  the class a module binds, into each override, and into the listeners of an event.\n\n\
                  A symbol is a name as `sharp show` takes it, as `Checkout.pay`. A class is each of its methods."
)]
pub struct TraceCommand {
    /// The names of methods, functions or classes.
    #[arg(required = true, value_name = "SYMBOL")]
    pub symbols: Vec<String>,

    /// How many lines to print before the rest is named alone, the nearest calls first.
    #[arg(long, value_name = "N", default_value_t = 400)]
    pub lines: usize,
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
        let mut trace = Trace::of(&server, self.lines);
        let mut shown = String::new();
        for symbol in &self.symbols {
            let declaration = match declaration(&server, symbol) {
                Ok(declaration) => declaration,
                Err(refused) => {
                    eprintln!("error: {refused}");
                    exit = ExitCode::FAILURE;

                    continue;
                }
            };
            match declaration.what {
                What::Callee(FunctionLikeIdentifier::Method(class, method)) => trace.call(class, method),
                What::Callee(FunctionLikeIdentifier::Function(function)) => {
                    trace.reach(Part::Method(word(""), function));
                }
                What::Callee(FunctionLikeIdentifier::Closure(..)) => {}
                What::Class(class) | What::Member { class, .. } => trace.whole_class(class),
            }

            let callers: Vec<String> = uses(&server, &declaration)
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
        trace.follow();
        trace.write(&mut shown)?;
        print!("{shown}");
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(exit)
    }
}

/// One part of the project a call runs.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// The method of the class, or the function when the class is empty.
    Method(Word, Word),
    /// What a class writes outside its methods, as its fields, and its constructor.
    Class(Word),
}

/// A file's calls and names, read once.
struct Written {
    file: Arc<File>,
    calls: Vec<(u32, Vec<CallTarget>)>,
    names: Vec<(u32, Word)>,
}

/// The parts of the project some calls run, the nearest first.
struct Trace<'s> {
    server: &'s Server,
    limit: usize,
    heard_by: Vec<(String, Word, String)>,
    /// The classes that override or implement each method, by the class and the method they do it for.
    overriders: HashMap<(Word, Word), Vec<Word>>,
    files: HashMap<FileId, Written>,
    queue: VecDeque<Part>,
    seen: HashSet<Part>,
    lines: usize,
    /// The files to print, in the order the calls reach them.
    order: Vec<FileId>,
    printed: HashMap<FileId, Vec<Span>>,
    /// The parts that are past the limit.
    left: Vec<Part>,
    /// The classes the printed code names.
    named: Vec<Word>,
    /// Each call on a value whose type is unknown.
    unknown: Vec<String>,
    /// Each call of a function a property holds.
    held: Vec<String>,
}

impl<'s> Trace<'s> {
    fn of(server: &'s Server, limit: usize) -> Self {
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

        Self {
            server,
            limit,
            heard_by: heard_by(server),
            overriders,
            files: HashMap::default(),
            queue: VecDeque::new(),
            seen: HashSet::default(),
            lines: 0,
            order: Vec::new(),
            printed: HashMap::default(),
            left: Vec::new(),
            named: Vec::new(),
            unknown: Vec::new(),
            held: Vec::new(),
        }
    }

    fn reach(&mut self, part: Part) {
        if self.seen.insert(part) {
            self.queue.push_back(part);
        }
    }

    /// Reaches the method a call names, and each one that can run in its place: those of the classes a module binds the
    /// class to, or else every override.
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
        if overriders.iter().any(|class| bound.contains(class)) {
            overriders.retain(|class| bound.contains(class));
        }
        for class in overriders {
            self.reach(Part::Method(class, method));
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
    }

    /// Follows every call, the nearest first, until the lines of the answer are spent.
    fn follow(&mut self) {
        while let Some(part) = self.queue.pop_front() {
            let spans = self.spans(part);
            let Some(file) = spans.first().map(|span| span.file_id) else {
                continue;
            };
            self.load(file);
            let Some(written) = self.files.get(&file) else {
                continue;
            };
            let source = written.file.sharp_source();
            let lines: usize = spans
                .iter()
                .flat_map(|span| {
                    source[span.start.offset as usize..span.end.offset as usize].split(|byte| *byte == b'\n')
                })
                .filter(|line| !line.trim_ascii().is_empty())
                .count();
            if self.lines >= self.limit {
                self.left.push(part);

                continue;
            }

            self.lines += lines;
            if !self.printed.contains_key(&file) {
                self.order.push(file);
            }
            self.printed.entry(file).or_default().extend(&spans);
            if let Part::Method(class, _) = part
                && !class.is_empty()
            {
                self.reach(Part::Class(class));
            }
            self.scan(file, &spans);
        }
    }

    /// The code of `part` the project writes, or none when it is a library's.
    fn spans(&self, part: Part) -> Vec<Span> {
        let codebase = self.server.codebase();
        let class = match part {
            Part::Method(class, _) | Part::Class(class) => codebase.get_class_like(class),
        };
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
                let methods: Vec<Span> = self.methods(class).into_iter().map(|(_, span)| span).collect();

                self.outside(class.span, &methods)
            }
            (Part::Class(_), None) => Vec::new(),
        }
    }

    /// Each method `class` writes but its constructor, with its place, in the order of the file.
    fn methods(&self, class: &ClassLikeMetadata) -> Vec<(Word, Span)> {
        let codebase = self.server.codebase();
        let mut methods: Vec<(Word, Span)> = class
            .methods
            .iter()
            .filter(|method| !method.as_bytes().eq_ignore_ascii_case(b"__construct"))
            .filter_map(|method| codebase.get_method(class.name, *method))
            .filter(|method| is_written(class, method) && method.span.file_id == class.span.file_id)
            .map(|method| (method.original_name, self.with_comment(method.span)))
            .collect();
        methods.sort_unstable_by_key(|(_, span)| span.start.offset);

        methods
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
                    // A property that computes its value runs the code its class writes for it.
                    CallTarget::Member { class, member } if self.is_computed(*class, *member) => {
                        reached.push((*at, Part::Class(*class)));
                    }
                    CallTarget::Unknown { member }
                        if source[*at as usize..]
                            .strip_prefix(member.as_bytes())
                            .is_some_and(|after| after.starts_with(b"(")) =>
                    {
                        self.unknown.push(format!("{} ({path}:{})", dotted(member.as_bytes()), line_of(*at)));
                    }
                    CallTarget::Property { property, .. } => {
                        let property = dotted(property.as_bytes());
                        self.held.push(format!("{} ({path}:{})", property.trim_start_matches('$'), line_of(*at)));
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
                Part::Method(class, method) if !class.is_empty() => self.call(class, method),
                Part::Method(..) => self.reach(part),
                Part::Class(class) => self.make(class),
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

    /// Reaches the class a `new` makes, and, when it is an event, the methods that hear it.
    fn make(&mut self, class: Word) {
        let Some(class) = self.server.codebase().get_class_like(class) else {
            return;
        };
        self.reach(Part::Class(class.name));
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

    /// The name of a part and its place.
    fn name_of(&self, part: Part) -> Option<String> {
        let codebase = self.server.codebase();
        let short = |name: Word| dotted(name.as_bytes()).rsplit('.').next().unwrap_or_default().to_owned();
        let (Part::Method(class, _) | Part::Class(class)) = part;
        let class = codebase.get_class_like(class);
        let (name, span) = match (part, class) {
            (Part::Method(_, method), Some(class)) => {
                let method = codebase.get_method(class.name, method)?;

                (format!("{}.{}", short(class.original_name), short(method.original_name)), method.name_span?)
            }
            (Part::Method(_, function), None) => {
                let function = codebase.get_function(function)?;

                (short(function.original_name), function.name_span?)
            }
            (Part::Class(_), class) => (short(class?.original_name), class?.name_span?),
        };
        let file = self.server.database().get(&span.file_id).ok()?;
        let line = file.line_number(file.contents_offset(span.start.offset, false)) + 1;

        Some(format!("{name} ({}:{line})", String::from_utf8_lossy(&file.name)))
    }

    /// Writes each file's printed code, then what the answer leaves out.
    fn write(&self, shown: &mut String) -> Result<(), Error> {
        let codebase = self.server.codebase();
        for id in &self.order {
            let file = self.server.database().get(id)?;
            let _ = writeln!(shown, "=== {} ===", String::from_utf8_lossy(&file.name));

            let spans = &self.printed[id];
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
                let skipped: Vec<String> = self
                    .methods(class)
                    .into_iter()
                    .filter(|(_, method)| !spans.contains(method))
                    .map(|(name, _)| dotted(name.as_bytes()))
                    .collect();
                if !skipped.is_empty() {
                    let named = first_of(&skipped, SKIPPED);
                    lines
                        .entry(line_of(class.span.end.offset.saturating_sub(1)))
                        .and_modify(|text| *text = format!("  not run: {named}\n{text}"));
                }
            }
            for text in lines.values() {
                shown.push_str(text);
            }
        }

        let _ = writeln!(shown, "===");
        let left: Vec<String> = self.left.iter().filter_map(|part| self.name_of(*part)).collect();
        if left.is_empty() && self.unknown.is_empty() && self.held.is_empty() {
            let _ = writeln!(shown, "Complete: every method of the project the code above calls is printed.");
        }
        if !left.is_empty() {
            let past = counted(self.limit, "line", "lines");
            let _ = writeln!(shown, "Also run, past {past}, `sharp trace` prints them: {}", left.join(", "));
        }
        if !self.unknown.is_empty() {
            let _ = writeln!(shown, "Not followed, because its type is unknown: {}", self.unknown.join(", "));
        }
        if !self.held.is_empty() {
            let _ = writeln!(shown, "Not followed, because a property holds the function: {}", self.held.join(", "));
        }
        let named: Vec<String> = self
            .named
            .iter()
            .filter_map(|name| codebase.get_class_like(*name))
            .filter(|class| is_printed(self.server, class) && !self.seen.contains(&Part::Class(class.name)))
            .filter_map(|class| self.name_of(Part::Class(class.name)))
            .collect();
        if !named.is_empty() {
            let _ = writeln!(shown, "Named above, with no method run: {}", named.join(", "));
        }

        Ok(())
    }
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
