//! Codebase reads: what a file's extension hooks and providers read while Mago analyzed the file,
//! so a later analysis runs them again when what they read changes.

use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;

use mago_hash::HashMap;
use mago_hash::HashSet;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::symbol::SymbolIdentifier;
use mago_database::file::FileId;
use mago_extension_api::Value;
use mago_extension_api::ValueReader;
use mago_extension_api::ValueWriter;
use mago_word::StableMap;
use mago_word::Word;
use mago_word::ascii_lowercase_word;
use mago_word::empty_word;
use mago_word::word;

use crate::effects::summary::initial_values;
use crate::external::ExternalAnalysisSession;
use crate::external::ExternalAnalyzerError;
use crate::external::error::protocol;
use crate::external::metadata;

/// The most reads one list holds: a file's hooks and providers can read each symbol of a large
/// codebase once.
const MAXIMUM_READS: usize = 1_000_000;

/// What the extension callbacks read from the codebase in one session.
#[derive(Debug, Default)]
pub struct SessionReads {
    /// What they read while Mago analyzed each file.
    pub files: HashMap<FileId, ExtensionReads>,
    /// What the project-level hooks, before the analysis and after it, read for no one file.
    pub project_hooks: ExtensionReads,
    /// The entries of each worker's class log the session's responses reported.
    pub class_logs: ClassLogs,
}

/// What extension callbacks read from the codebase, kept apart by what a read can change. Its maps and sets encode in
/// the order of their keys, so equal reads encode to the same bytes in every process.
///
/// The worker sorts each read by the plugin that made it, in any callback: a plugin that registers a provider may answer
/// it from what it read.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExtensionReads {
    /// What plugins with no provider read, which decides only the issues reported.
    pub issues: FileReads,
    /// What plugins with a provider read, which can change the analyzed code too.
    pub code: FileReads,
    /// How many entries of each worker's class log the callbacks read, by the id the worker drew at its start: a
    /// callback may keep what any class its worker loaded before it ran left behind.
    pub classes: StableMap<u64, u32>,
    /// What the after-analysis hooks read, which decides what they report on files the next pass may not analyze.
    pub after_analysis: FileReads,
}

impl ExtensionReads {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty() && self.code.is_empty() && self.classes.is_empty() && self.after_analysis.is_empty()
    }

    pub fn extend(&mut self, other: ExtensionReads) {
        self.issues.extend(other.issues);
        self.code.extend(other.code);
        self.after_analysis.extend(other.after_analysis);
        for (worker, end) in other.classes {
            read_to(&mut self.classes, worker, end);
        }
    }
}

/// Notes that callbacks read `worker`'s class log up to `end`, the furthest end any of them read.
fn read_to(classes: &mut StableMap<u64, u32>, worker: u64, end: u32) {
    let read = classes.entry(worker).or_default();
    *read = (*read).max(end);
}

/// The codebase reads one response reports, as the SDK writes them: the issue reads, then the code reads, then the
/// class loads of the worker, whose end the callbacks read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResponseReads {
    issues: SentReads,
    code: SentReads,
    loads: ClassLoads,
}

impl ResponseReads {
    pub(super) fn decode(reader: &mut ValueReader<'_>) -> Result<Self, ExternalAnalyzerError> {
        Ok(Self {
            issues: SentReads::decode(reader)?,
            code: SentReads::decode(reader)?,
            loads: ClassLoads::decode(reader)?,
        })
    }

    /// Takes the answer of each read the lists this response sends whole hold, against `codebase`, the codebase the
    /// callbacks read. A list named by its number was answered when its worker sent it, in the same session.
    pub(super) fn answer(&mut self, codebase: &CodebaseMetadata, session: &ExternalAnalysisSession) {
        for reads in [&mut self.issues.reads, &mut self.code.reads].into_iter().flatten() {
            reads.answer(codebase, session);
        }
    }
}

/// One list of reads a response names: the number its worker sent it under, and the list itself the first time the
/// worker sends it in the session's generation. Providers and hooks often read the same symbols on every call, so the
/// list goes whole once and by its number after.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SentReads {
    number: u32,
    reads: Option<FileReads>,
}

impl SentReads {
    fn decode(reader: &mut ValueReader<'_>) -> Result<Self, ExternalAnalyzerError> {
        let number = reader.read_u32("codebase reads number")?;
        let reads = if reader.read_bool("codebase reads sent")? { Some(FileReads::decode(reader)?) } else { None };

        Ok(Self { number, reads })
    }
}

/// What a session's responses reported, as the workers sent it: each list of reads once, by its worker and number,
/// and the numbers each file's callbacks read, which [`RecordedReads::into_session_reads`] joins once the session ends.
#[derive(Debug, Default)]
pub(super) struct RecordedReads {
    lists: HashMap<(u64, u32), FileReads>,
    files: HashMap<Option<FileId>, ReadLists>,
    after_analysis: ReadLists,
    class_logs: ClassLogs,
}

/// The lists of reads one file's callbacks read, or the before-analysis hooks', each by its worker and number.
#[derive(Debug, Default)]
struct ReadLists {
    issues: HashSet<(u64, u32)>,
    code: HashSet<(u64, u32)>,
    classes: StableMap<u64, u32>,
}

impl RecordedReads {
    /// Records what the callbacks read while Mago analyzed `file_id`, or what the before-analysis hooks read, with the
    /// class loads their worker reported.
    ///
    /// # Errors
    ///
    /// Returns an error when the response names a list its worker never sent in this session.
    pub(super) fn record(
        &mut self,
        file_id: Option<FileId>,
        reads: ResponseReads,
    ) -> Result<(), ExternalAnalyzerError> {
        let worker = reads.loads.worker;
        let end = reads.loads.end();
        if !reads.loads.classes.is_empty() {
            self.class_logs.record(reads.loads);
        }

        let issues = self.keep(worker, reads.issues)?;
        let code = self.keep(worker, reads.code)?;
        if issues.is_none() && code.is_none() && end == 0 {
            return Ok(());
        }

        let lists = self.files.entry(file_id).or_default();
        lists.issues.extend(issues);
        lists.code.extend(code);
        if end != 0 {
            read_to(&mut lists.classes, worker, end);
        }

        Ok(())
    }

    /// Records what the after-analysis hooks read, as [`Self::record`] records a file's.
    ///
    /// # Errors
    ///
    /// Returns an error when the response names a list its worker never sent in this session.
    pub(super) fn record_after_analysis(&mut self, reads: ResponseReads) -> Result<(), ExternalAnalyzerError> {
        let worker = reads.loads.worker;
        if !reads.loads.classes.is_empty() {
            self.class_logs.record(reads.loads);
        }

        let issues = self.keep(worker, reads.issues)?;
        let code = self.keep(worker, reads.code)?;
        self.after_analysis.issues.extend(issues);
        self.after_analysis.code.extend(code);

        Ok(())
    }

    /// Keeps the list `sent` names, and returns its key, or None when it holds no read.
    fn keep(&mut self, worker: u64, sent: SentReads) -> Result<Option<(u64, u32)>, ExternalAnalyzerError> {
        let key = (worker, sent.number);
        let reads = match sent.reads {
            Some(reads) => self.lists.entry(key).insert_entry(reads).into_mut(),
            None => self.lists.get(&key).ok_or_else(|| {
                protocol(format!("a worker named codebase reads {} it never sent in this session", sent.number))
            })?,
        };

        Ok((!reads.is_empty()).then_some(key))
    }

    /// Joins the lists each file's callbacks read into what they read.
    #[must_use]
    pub(super) fn into_session_reads(self) -> SessionReads {
        let join = |numbers: &HashSet<(u64, u32)>| {
            let mut reads = FileReads::default();
            for list in numbers.iter().filter_map(|key| self.lists.get(key)) {
                reads.symbols.extend(&list.symbols);
                reads.listings.extend(&list.listings);
            }

            reads
        };

        let mut session = SessionReads::default();
        for (file_id, lists) in &self.files {
            let reads = ExtensionReads {
                issues: join(&lists.issues),
                code: join(&lists.code),
                classes: lists.classes.clone(),
                ..ExtensionReads::default()
            };
            match file_id {
                Some(file_id) => {
                    session.files.insert(*file_id, reads);
                }
                None => session.project_hooks = reads,
            }
        }
        session.project_hooks.after_analysis = join(&self.after_analysis.issues);
        session.project_hooks.after_analysis.extend(join(&self.after_analysis.code));
        session.class_logs = self.class_logs;

        session
    }
}

/// The entries of one worker's class log a response reports.
///
/// The log holds the classes the worker declared from a `.sharp` file and those it was asked for and never declared, in
/// the order it met them, each by its lowercase name. The SDK sends the entries Mago has not had yet with each
/// response's reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassLoads {
    /// The id the worker drew at its start.
    pub worker: u64,
    /// The place of the first entry in the worker's log.
    pub from: u32,
    /// The entries, in their order in the log.
    pub classes: Vec<Word>,
}

impl ClassLoads {
    /// The place after the last entry, which the callbacks that sent them read up to.
    #[must_use]
    pub fn end(&self) -> u32 {
        self.from.saturating_add(u32::try_from(self.classes.len()).unwrap_or(u32::MAX))
    }

    fn decode(reader: &mut ValueReader<'_>) -> Result<Self, ExternalAnalyzerError> {
        let worker = reader.read_u64("class loads worker")?;
        let from = reader.read_u32("class loads start")?;
        let count = reader.read_count("class loads", MAXIMUM_READS)?;
        let classes = std::iter::repeat_with(|| Ok(word(reader.read_bytes("class load")?)))
            .take(count)
            .collect::<Result<_, ExternalAnalyzerError>>()?;

        Ok(Self { worker, from, classes })
    }
}

/// Each worker's class log, as far as responses reported it, by the id the worker drew at its start, which encodes in
/// the order of the ids.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClassLogs(StableMap<u64, Vec<Word>>);

impl ClassLogs {
    /// Places the entries `loads` reports in their worker's log.
    pub fn record(&mut self, loads: ClassLoads) {
        let log = self.0.entry(loads.worker).or_default();
        let from = loads.from as usize;
        let end = from + loads.classes.len();
        if log.len() < end {
            log.resize(end, empty_word());
        }
        for (entry, class) in log[from..end].iter_mut().zip(loads.classes) {
            *entry = class;
        }
    }

    /// Places every entry of `other`'s logs in these.
    pub fn extend(&mut self, other: ClassLogs) {
        for (worker, log) in other.0 {
            let held = self.0.entry(worker).or_default();
            held.resize(held.len().max(log.len()), empty_word());
            for (entry, class) in held.iter_mut().zip(log) {
                if !class.is_empty() {
                    *entry = class;
                }
            }
        }
    }
}

/// What one file's extension hooks and providers read from the codebase, whose sets encode in the order of their items.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileReads {
    /// The class-likes, functions, constants and members they read, each by the query it was read with, with the
    /// answer the read got, as [`read_answer`] hashes the value the worker received. A class-like's answer holds its
    /// members, parents and attributes, as the worker receives them.
    pub symbols: StableMap<SymbolRead, u64>,
    /// The sets of names they read whole, each with the answer the read got, as [`Listing::answer`] hashes it against
    /// the codebase the read was made on. A later analysis compares that answer, never one taken after an edit, since
    /// a host can keep what it read in its own memory.
    pub listings: StableMap<Listing, u64>,
}

/// One read of a symbol: the codebase query a hook or provider made, and the symbol it named.
///
/// The symbol is keyed as the reference graph keys one, `(name, "")` for a top-level one and `(class, member)` for a
/// member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct SymbolRead {
    /// The query: `GET_CLASS_LIKES` of any kind, `GET_FUNCTIONS`, `GET_CONSTANTS`, or one of the member queries.
    pub operation: u8,
    pub symbol: SymbolIdentifier,
}

impl SymbolRead {
    /// The read of the top-level `name` by `operation`, as written but its leading `\`: a class-like or a constant as
    /// written, which the codebase keys, spec section 24, and a function in lowercase.
    #[must_use]
    pub fn new(operation: u8, name: &[u8]) -> Self {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        let name = if operation == metadata::GET_FUNCTIONS { ascii_lowercase_word(name) } else { word(name) };

        Self { operation, symbol: (name, empty_word()) }
    }

    /// The read of `member` of `class` by the member query `operation`, the class as written but its leading `\`.
    #[must_use]
    pub fn member(operation: u8, class: &[u8], member: &[u8]) -> Self {
        Self { operation, symbol: (word(class.strip_prefix(b"\\").unwrap_or(class)), word(member)) }
    }
}

/// A set of names a hook or provider read whole, which changes when a name joins or leaves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Listing {
    /// The class-likes of one kind, by the class-like kind filter of the codebase query protocol.
    ClassLikes(u8),
    Functions,
    Constants,
    /// The class-likes that extend, implement, or use this class-like directly, by its name as written, which the
    /// codebase keys, spec section 24.
    DirectDescendants(Word),
    /// Every class-like below this class-like, by its name as written.
    Descendants(Word),
    /// Whether this namespace exists.
    Namespace(Word),
    /// The methods a search across classes finds, with the fields it projects, by the search as the worker wrote it.
    Methods(Word),
    /// The initial values a read of a property's initial value can run, spec section 29: every PHP# property that
    /// declares one.
    InitialValues,
    /// The methods an interop attribute, by its mark, gives a PHP function name, by that name in any case, spec section
    /// 23.
    InteropNamesakes(Word, Word),
}

impl FileReads {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty() && self.listings.is_empty()
    }

    pub fn extend(&mut self, other: FileReads) {
        self.symbols.extend(other.symbols);
        self.listings.extend(other.listings);
    }

    /// Whether these reads hold every read of `other`.
    #[must_use]
    pub fn includes(&self, other: &FileReads) -> bool {
        other.symbols.keys().all(|symbol| self.symbols.contains_key(symbol))
            && other.listings.keys().all(|listing| self.listings.contains_key(listing))
    }

    /// Takes the answer of each symbol and each listing these reads read against `codebase`, the codebase they were made
    /// on.
    pub(super) fn answer(&mut self, codebase: &CodebaseMetadata, session: &ExternalAnalysisSession) {
        for (read, answer) in &mut self.symbols {
            *answer = read_answer(*read, codebase, session);
        }
        for (listing, answer) in &mut self.listings {
            *answer = listing.answer(codebase, session);
        }
    }

    /// Reads a list of reads as the SDK writes it: a count, then each read's codebase query
    /// operation, argument, and name. Each symbol and listing it reads has no answer until [`FileReads::answer`] takes
    /// it.
    pub(super) fn decode(reader: &mut ValueReader<'_>) -> Result<Self, ExternalAnalyzerError> {
        let mut reads = Self::default();
        for _ in 0..reader.read_count("codebase reads", MAXIMUM_READS)? {
            let operation = reader.read_u8("codebase read operation")?;
            let argument = reader.read_u8("codebase read argument")?;
            reads.record(operation, argument, reader.read_bytes("codebase read name")?)?;
        }

        Ok(reads)
    }

    fn record(&mut self, operation: u8, argument: u8, name: &[u8]) -> Result<(), ExternalAnalyzerError> {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        match (operation, argument) {
            // A class-like stays as written, which the codebase keys where the read is matched, spec section 24.
            (metadata::GET_CLASS_LIKES | metadata::GET_FUNCTIONS | metadata::GET_CONSTANTS, 0) if !name.is_empty() => {
                self.symbols.insert(SymbolRead::new(operation, name), 0);
            }
            (operation, 0) if metadata::MEMBER_QUERIES.contains(&operation) => {
                let mut parts = name.splitn(2, |byte| *byte == 0);
                let (Some(class @ [_, ..]), Some(member @ [_, ..])) = (parts.next(), parts.next()) else {
                    return Err(protocol(format!(
                        "a worker recorded member read {operation} of `{}` with no class and member",
                        String::from_utf8_lossy(name)
                    )));
                };
                self.symbols.insert(SymbolRead::member(operation, class, member), 0);
            }
            (metadata::LIST_CLASS_LIKES, filter) if filter <= metadata::ENUM => {
                self.listings.insert(Listing::ClassLikes(filter), 0);
            }
            (metadata::LIST_FUNCTIONS, 0) => {
                self.listings.insert(Listing::Functions, 0);
            }
            (metadata::LIST_CONSTANTS, 0) => {
                self.listings.insert(Listing::Constants, 0);
            }
            (metadata::GET_CLASS_LIKE_RELATIONS, metadata::DIRECT_DESCENDANTS) if !name.is_empty() => {
                self.listings.insert(Listing::DirectDescendants(word(name)), 0);
            }
            (metadata::GET_CLASS_LIKE_RELATIONS, metadata::ALL_DESCENDANTS) if !name.is_empty() => {
                self.listings.insert(Listing::Descendants(word(name)), 0);
            }
            (metadata::CHECK_EXISTENCE, metadata::EXISTS_NAMESPACE) if !name.is_empty() => {
                self.listings.insert(Listing::Namespace(word(name)), 0);
            }
            (metadata::FIND_METHODS, 0) => {
                self.listings.insert(Listing::Methods(metadata::method_search(name)?), 0);
            }
            _ => {
                return Err(protocol(format!(
                    "a worker recorded unknown codebase read {operation}/{argument} of `{}`",
                    String::from_utf8_lossy(name)
                )));
            }
        }

        Ok(())
    }
}

impl Listing {
    /// Answers this listing against `codebase` as a hash, a method search with each method it finds as the worker reads
    /// it from `session`'s files. Two codebases answer it alike exactly when no name joined or left the set it lists,
    /// and no method a search finds changed what the search projects of it.
    #[must_use]
    pub fn answer(&self, codebase: &CodebaseMetadata, session: &ExternalAnalysisSession) -> u64 {
        let mut hasher = DefaultHasher::new();
        match self {
            Self::ClassLikes(filter) => hash_names(&mut hasher, metadata::class_like_names(codebase, *filter)),
            Self::Functions => hash_names(&mut hasher, metadata::function_names(codebase)),
            Self::Constants => hash_names(&mut hasher, metadata::constant_names(codebase)),
            Self::DirectDescendants(name) => {
                hash_names(&mut hasher, metadata::direct_descendants(codebase, *name));
            }
            Self::Descendants(name) => hash_names(&mut hasher, codebase.get_class_descendants(*name)),
            Self::Namespace(name) => codebase.namespace_exists(*name).hash(&mut hasher),
            Self::Methods(search) => {
                let mut found = ValueWriter::new();
                // A search that fails, as one that finds more methods than an answer holds, answers apart from each
                // result one gives.
                let failed = metadata::write_found_methods(search.as_bytes(), &mut found, codebase, session).is_err();
                failed.hash(&mut hasher);
                hash_values(&mut hasher, &found.finish());
            }
            Self::InitialValues => {
                let mut properties = initial_values(codebase);
                properties.sort_unstable_by(|left, right| {
                    (left.0.as_bytes(), left.1.as_bytes()).cmp(&(right.0.as_bytes(), right.1.as_bytes()))
                });
                for (class, property) in properties {
                    (class.as_bytes(), property.as_bytes()).hash(&mut hasher);
                }
            }
            Self::InteropNamesakes(mark, name) => {
                let mut methods = codebase.interop_namesakes(*mark, *name).to_vec();
                methods.sort_unstable_by(|left, right| {
                    (left.0.as_bytes(), left.1.as_bytes()).cmp(&(right.0.as_bytes(), right.1.as_bytes()))
                });
                for (class, method) in methods {
                    (class.as_bytes(), method.as_bytes()).hash(&mut hasher);
                }
            }
        }

        hasher.finish()
    }
}

/// Answers `read` against `codebase` as a hash of the one value the worker receives for it.
///
/// The value is hashed as the codebase query protocol writes it, or null. Two codebases answer the read alike exactly
/// when the worker would receive the same value.
#[must_use]
pub fn read_answer(read: SymbolRead, codebase: &CodebaseMetadata, session: &ExternalAnalysisSession) -> u64 {
    let (name, member) = (read.symbol.0.as_bytes(), read.symbol.1.as_bytes());
    let value = if member.is_empty() {
        metadata::symbol(read.operation, name, codebase, session)
    } else {
        metadata::member(read.operation, name, member, codebase, session, &mut metadata::TypeObjects::default())
    };
    let mut hasher = DefaultHasher::new();
    match value {
        Ok(value) => hash_values(&mut hasher, &[value.unwrap_or(Value::Null)]),
        // A read the protocol fails to write answers apart from each value it writes.
        Err(_) => true.hash(&mut hasher),
    }

    hasher.finish()
}

/// What an edit can change of `symbol` for the code that references it.
///
/// That is the [`read_answer`] of each kind its name can stand for: the class-like, the function and the constant of a
/// top-level name, or what each member query gives for a member. A class-like adds each member it has once populated,
/// inherited ones included, with the class that declares it.
pub fn change_fingerprint(
    symbol: SymbolIdentifier,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> u64 {
    let (name, member) = (symbol.0.as_bytes(), symbol.1.as_bytes());
    let reads: Vec<SymbolRead> = if member.is_empty() {
        [metadata::GET_CLASS_LIKES, metadata::GET_FUNCTIONS, metadata::GET_CONSTANTS]
            .into_iter()
            .map(|operation| SymbolRead::new(operation, name))
            .collect()
    } else {
        metadata::MEMBER_QUERIES.into_iter().map(|operation| SymbolRead::member(operation, name, member)).collect()
    };
    let mut hasher = DefaultHasher::new();
    for read in reads {
        read_answer(read, codebase, session).hash(&mut hasher);
    }
    let answer = hasher.finish();
    let Some(class) = symbol.1.is_empty().then(|| codebase.get_class_like(symbol.0)).flatten() else {
        return answer;
    };
    let member = |kind: u8, name: &Word, class: Word| {
        let mut hasher = DefaultHasher::new();
        (kind, name.as_bytes(), class.as_bytes()).hash(&mut hasher);
        hasher.finish()
    };
    let members = class
        .declaring_method_ids
        .iter()
        .map(|(name, id)| member(0, name, id.get_class_name()))
        .chain(class.appearing_method_ids.iter().map(|(name, id)| member(1, name, id.get_class_name())))
        .chain(class.declaring_property_ids.iter().map(|(name, declaring)| member(2, name, *declaring)))
        .chain(class.appearing_property_ids.iter().map(|(name, declaring)| member(3, name, *declaring)))
        .chain(class.constants.keys().map(|name| member(4, name, empty_word())))
        .chain(class.enum_cases.keys().map(|name| member(5, name, empty_word())))
        .fold(0u64, u64::wrapping_add);
    let mut hasher = DefaultHasher::new();
    (answer, members).hash(&mut hasher);

    hasher.finish()
}

/// Hashes `values` by their kinds and contents, each float by its bits.
pub(super) fn hash_values(hasher: &mut DefaultHasher, values: &[Value]) {
    values.len().hash(hasher);
    for value in values {
        hash_value(hasher, value);
    }
}

/// Hashes `value` by its kind and contents, a shared node as the value it holds.
fn hash_value(hasher: &mut DefaultHasher, value: &Value) {
    match value {
        Value::Null => 0u8.hash(hasher),
        Value::Bool(value) => (1u8, value).hash(hasher),
        Value::Int(value) => (2u8, value).hash(hasher),
        Value::Float(value) => (3u8, value.to_bits()).hash(hasher),
        Value::String(value) => (4u8, value).hash(hasher),
        Value::List(values) => {
            5u8.hash(hasher);
            hash_values(hasher, values);
        }
        Value::Map(entries) => {
            (6u8, entries.len()).hash(hasher);
            for (key, value) in entries {
                key.hash(hasher);
                hash_values(hasher, std::slice::from_ref(value));
            }
        }
        Value::Object { class, properties } => {
            (7u8, class, properties.len()).hash(hasher);
            for (name, value) in properties {
                name.hash(hasher);
                hash_values(hasher, std::slice::from_ref(value));
            }
        }
        Value::Case { enumeration, case } => (8u8, enumeration, case).hash(hasher),
        Value::Shared(value) => hash_value(hasher, value),
    }
}

fn hash_names(hasher: &mut DefaultHasher, names: impl IntoIterator<Item = Word>) {
    let mut names = names.into_iter().collect::<Vec<_>>();
    names.sort_unstable_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    for name in names {
        name.as_bytes().hash(hasher);
    }
}
