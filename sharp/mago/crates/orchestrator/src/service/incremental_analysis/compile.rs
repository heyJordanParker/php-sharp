//! Compiles each `.sharp` file of the last analysis into the `.sharpc` file the engine runs.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use mago_hash::HashMap;
use mago_hash::HashSet;
use rayon::prelude::*;
use serde::Deserialize;
use serde::Serialize;
use xxhash_rust::xxh3::xxh3_64;

use mago_allocator::LocalArena;
use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::artifacts::LoweringInput;
use mago_analyzer::code::IssueCode;
use mago_analyzer::effects::EffectSummary;
use mago_analyzer::effects::Effects;
use mago_analyzer::external::ExternalAnalysisSession;
use mago_analyzer::external::Listing;
use mago_codex::graph::strongly_connected_parts;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::module::ModuleKind;
use mago_codex::metadata::module::ModuleMetadata;
use mago_codex::metadata::module::STANDARD_LIBRARY_NAMESPACE;
use mago_codex::metadata::module::top_dispatcher_namespaces;
use mago_codex::reference::CascadeEdge;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::reference::SymbolReferences;
use mago_codex::symbol::SymbolIdentifier;
use mago_codex::ttype::TType;
use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_names::resolver::NameResolver;
use mago_names::short_name;
use mago_objects::Batch;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::Tree;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_semantics::SEMANTICS_ISSUE_CODE;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::InlineForm;
use mago_sharp_bridge::InlineForms;
use mago_sharp_bridge::Refusal;
use mago_sharp_bridge::Unit;
use mago_sharp_bridge::check;
use mago_sharp_bridge::function_type_fingerprint;
use mago_sharp_bridge::inline_forms;
use mago_sharp_bridge::lower;
use mago_sharp_bridge::type_text;
use mago_sharp_bridge::unit;
use mago_sharp_bridge::unit::Input;
use mago_sharp_bridge::unit::Library;
use mago_sharp_bridge::unit::Read;
use mago_sharp_bridge::unit::Reads;
use mago_sharp_bridge::unit::SOURCE_LISTING;
use mago_sharp_bridge::unit::encode;
use mago_sharp_bridge::unit::key;
use mago_sharp_bridge::unit::source_hash;
use mago_sharp_lean::Reach;
use mago_sharp_lean::Translation;
use mago_sharp_lean::refusals;
use mago_sharp_lean::translate;
use mago_syntax::dialect::Dialect;
use mago_syntax::error::PARSE_ERROR_CODE;
use mago_syntax::error::SYNTAX_ERROR_CODE;
use mago_syntax::parser::parse_file_with_settings;
use mago_word::Word;
use mago_word::WordSet;
use mago_word::empty_word;
use mago_word::word;

use super::IncrementalAnalysisService;
use super::codex::LibraryCodex;
use crate::error::OrchestratorError;
use crate::service::phase::Phase;

/// The folder Composer installs packages into. `composer.lock` stands for every file in it.
const VENDOR: &[u8] = b"vendor/";

/// The input that changes whenever Composer changes `vendor/`, of every compiled file but the standard library's, which
/// stamps its own sources alone, as PHP# releases it.
const COMPOSER_LOCK: &[u8] = b"composer.lock";

/// The file of a folder's module, spec section 32.
const MODULE_FILE: &str = "Module.sharp";

/// What [`IncrementalAnalysisService::compile`] made of one `.sharp` file, or of a plain PHP file whose class the
/// engine would refuse to link.
#[derive(Debug)]
pub enum Compilation<Written = Vec<u8>> {
    /// What its folder's [`Folder::write`] gave for the bytes of its `.sharpc` file.
    Accepted(Written),
    /// Its error-level issues, which stop it from running.
    Refused(IssueCollection),
    /// Its `.sharpc` file holds the bytes this compile would write, or bytes the engine treats the same: the caller
    /// vouched it is the one the last compile wrote, its key held, and each input kept the stamp it holds, or the hash
    /// of the declarations it names, so the compile neither read it nor gives its bytes.
    Kept,
}

/// A `.sharp` file lowered and its Lean translation, or the errors that refused it.
type Lowered = Result<(LoweredUnit, Translation), IssueCollection>;

/// A file that keeps its compiled file: the compiled file's bytes, none when the compile keeps it unread, and what the
/// last compile kept of it, taken out of the last record, which the next record holds in its place.
type KeptFile = (Option<Vec<u8>>, StoredFile);

/// A folder [`IncrementalAnalysisService::compile`] compiles into.
pub struct Folder<'folder, Written = Vec<u8>> {
    /// The [`CompiledFiles`] the last compile into the folder kept, which the compile takes the record of each file it
    /// keeps out of, to carry into the next one.
    pub last: CompiledFiles,
    /// The compiled file of a file in the folder, or none when no file is there.
    pub compiled: &'folder CompiledReader<'folder>,
    /// Whether a file's compiled file in the folder is the one the last compile wrote, as the caller knows from the
    /// file's status.
    pub intact: &'folder mut dyn FnMut(&File) -> bool,
    /// Takes the bytes of an accepted file's compiled file the moment the compile makes them, from any of its threads,
    /// and gives what [`Compilation::Accepted`] holds of it, a failed write included, so no file's bytes wait on
    /// another file's.
    pub write: &'folder CompiledWriter<'folder, Written>,
}

/// What gives a file's compiled file in a [`Folder`], or none when no file is there, from any thread.
pub type CompiledReader<'folder> = dyn Fn(&File) -> Result<Option<Vec<u8>>, DatabaseError> + Sync + 'folder;

/// What takes the bytes of a file's compiled file in a [`Folder`], from any thread.
pub type CompiledWriter<'folder, Written> = dyn Fn(&File, Vec<u8>) -> Written + Sync + 'folder;

/// What [`IncrementalAnalysisService::compile`] made of each file of one folder, and the [`CompiledFiles`] the next
/// compile into the folder keeps files by.
pub type Compiled<Written = Vec<u8>> = (Vec<(FileId, Compilation<Written>)>, CompiledFiles);

#[cfg(test)]
thread_local! {
    /// The name of each file whose key [`IncrementalAnalysisService::current_key`] computed on this thread.
    static CURRENT_KEYS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A `.sharp` file lowered, or the errors that refused it, and its Lean translation until the laws' check takes it.
type Lowering = (Result<LoweredUnit, IssueCollection>, Option<Translation>);

/// A file a folder keeps or lowered, its compilation there, and what the next compile into the folder keeps of it.
type Made<'files, Written> = (&'files Arc<File>, Compilation<Written>, Option<Record>);

/// What a compile holds of one folder it compiles into while it lowers.
struct Target<'folder, Written> {
    folder: Folder<'folder, Written>,
    /// The errors that refuse a file in the folder, by file.
    errors: HashMap<FileId, IssueCollection>,
    /// Each file that keeps its compiled file in the folder.
    kept: HashMap<FileId, KeptFile>,
    /// Each file that keeps the refusal the last compile into the folder gave it.
    kept_refusals: HashMap<FileId, RefusedFile>,
    /// Each file lowered for the folder, by its place in the compile's lowerings.
    lowered: HashMap<FileId, usize>,
    /// The inputs every file's key reads beside its own, as this compile computes the folder's keys against.
    key_inputs: KeyInputs,
}

impl<'folder, Written> Target<'folder, Written> {
    fn new(folder: Folder<'folder, Written>, errors: HashMap<FileId, IssueCollection>) -> Self {
        Self {
            folder,
            errors,
            kept: HashMap::default(),
            kept_refusals: HashMap::default(),
            lowered: HashMap::default(),
            key_inputs: KeyInputs::default(),
        }
    }

    /// The inline forms of the files of `library` the folder lowered, from `lowerings`, then of those it keeps.
    fn library_forms(&self, library: &[&Arc<File>], lowerings: &[Lowering]) -> Vec<(Vec<u8>, InlineForm)> {
        let lowered = library
            .iter()
            .filter_map(|file| self.lowered.get(&file.id))
            .filter_map(|lowering| lowerings[*lowering].0.as_ref().ok())
            .flat_map(|lowered| lowered.forms.iter().cloned());
        let kept = library
            .iter()
            .filter_map(|file| self.kept.get(&file.id))
            .flat_map(|(_, record)| record.forms.iter().cloned());

        lowered.chain(kept).collect()
    }

    /// The id `names` gives each path of the folder's last [`CompiledFiles::paths`] that a file the folder keeps unread
    /// names, by the path's place there, or none for a path no such file names. Each such path goes in `stamped`, the
    /// paths the compile stamps before it builds any file's inputs.
    fn recorded<'names>(
        &'names self,
        names: &mut InputNames<'names>,
        stamped: &mut BTreeMap<PathId, &'names [u8]>,
    ) -> Vec<Option<PathId>> {
        let last = &self.folder.last;
        let mut in_use = vec![false; last.paths.len()];
        let unread = self.kept.values().filter(|(bytes, _)| bytes.is_none()).flat_map(|(_, record)| &record.inputs);
        for (place, _) in unread {
            if let Some(used) = in_use.get_mut(*place as usize) {
                *used = true;
            }
        }

        in_use
            .into_iter()
            .zip(&last.paths)
            .map(|(used, path)| {
                used.then(|| {
                    let id = names.id(Cow::Borrowed(&path.path));
                    stamped.insert(id, &path.path);
                    id
                })
            })
            .collect()
    }
}

/// What a compile holds of one folder it compiles into once the laws are checked, beside its [`Target`].
struct Inputs {
    /// The issues of each file whose law is not proved, which refuse it in the folder.
    refused: HashMap<FileId, IssueCollection>,
    /// The hash of the declarations of each file the folder accepts, where it is not all zero.
    read_by_declarations: HashMap<FileId, [u8; 16]>,
    /// The inputs of each file the folder keeps or lowered beside the inputs of every file, in path order.
    input_paths: HashMap<FileId, Vec<InputPath>>,
}

impl Inputs {
    /// Whether `target`'s folder accepts `file`: no law refuses it, and it keeps its compiled file or lowered, from
    /// `lowerings`.
    fn accepted<Written>(&self, target: &Target<'_, Written>, file: &File, lowerings: &[Lowering]) -> bool {
        !self.refused.contains_key(&file.id)
            && (target.kept.contains_key(&file.id)
                || target.lowered.get(&file.id).is_some_and(|lowering| lowerings[*lowering].0.is_ok()))
    }
}

/// Whether `left` and `right` hold the same issues, each as many times, in any order: the analysis gathers a file's
/// errors from each check that reports them, in no fixed order between compiles.
fn same_issues(left: &IssueCollection, right: &IssueCollection) -> bool {
    let mut unmatched: Vec<&Issue> = right.iter().collect();

    left.len() == right.len()
        && left.iter().all(|issue| {
            unmatched.iter().position(|other| *other == issue).map(|found| unmatched.swap_remove(found)).is_some()
        })
}

/// `file` refused with `issues`, and `refusal` for the next compile to keep.
fn refused_with<Written>(file: &Arc<File>, issues: IssueCollection, refusal: RefusedFile) -> Made<'_, Written> {
    (file, Compilation::Refused(issues), Some(Record::Refused(refusal)))
}

/// The fingerprint of each of `forms`, by its name.
fn fingerprints_of(forms: &[(Vec<u8>, InlineForm)]) -> HashMap<Vec<u8>, u64> {
    forms.iter().map(|(name, form)| (name.clone(), form.fingerprint())).collect()
}

/// A lowered `.sharp` file, with what its inputs depend on.
#[derive(Debug)]
struct LoweredUnit {
    unit: Unit,
    /// The inline forms of a standard library file, or none of another file.
    forms: Vec<(Vec<u8>, InlineForm)>,
    /// Each class-like of the file's namespace that would win over a default class-like it names, in order.
    namespace_classes: Vec<Word>,
    /// Whether the file's code reaches a PHP# extension member, spec section 26.
    reaches_extension: bool,
}

/// What [`IncrementalAnalysisService::compile`] keeps of each `.sharp` file it accepted, by the file's name, so the
/// next compile keeps the file's compiled file while its key holds.
///
/// Each list it keeps is in order, so two compiles of one tree by one checker build encode the same bytes on any
/// number of threads.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CompiledFiles {
    files: BTreeMap<Vec<u8>, StoredFile>,
    /// Each `.sharp` file the last compile refused, by its name, so the next compile refuses it again without lowering
    /// it while its refusal holds.
    refused: BTreeMap<Vec<u8>, RefusedFile>,
    /// Each workspace path a file of `files` names as its own input, once, in byte order, with the stamp it had, so the
    /// next compile stamps each path once and keeps every file none of whose inputs changed with no input built.
    paths: Vec<RecordedPath>,
    /// The inputs every file reads beside its own, which the generation's inputs list names first, each by its place in
    /// [`Self::paths`], in path order, so a change to one of them builds the inputs of every file again.
    every_file: Vec<PathId>,
    /// The standard library the files compiled against, which each compiled file's header names, so a change to it
    /// builds the inputs of every file again.
    #[serde(with = "RecordedLibrary")]
    library: Library,
    /// The inputs every file's key reads beside its own, as the compile that wrote these computed the keys against.
    key_inputs: KeyInputs,
}

/// How [`CompiledFiles`] records a [`Library`].
#[derive(Serialize, Deserialize)]
#[serde(remote = "Library")]
struct RecordedLibrary {
    native_fingerprint: [u8; 16],
    version: Vec<u8>,
}

/// A path of [`CompiledFiles::paths`]: its stamp, and the hash of its file's declarations where a compiled file reads
/// it through them, spec section 27, or all zero.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecordedPath {
    path: Vec<u8>,
    size: u64,
    mtime_ns: i64,
    hash: [u8; 16],
    declarations_hash: [u8; 16],
}

impl RecordedPath {
    /// Whether `input`, this compile's stamp of the path, is the stamp the path had.
    fn holds(&self, input: &Input) -> bool {
        (self.size, self.mtime_ns, self.hash) == (input.size, input.mtime_ns, input.hash)
    }
}

/// Why [`CompiledFiles`] holds a file refused, with the issues that refused it.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum RefusedFile {
    /// The errors the analysis reported in it, which hold while the next compile's analysis reports the same, and each
    /// class-like it declares, by its full name, so the class map leads a load of one to the file's refusal.
    Errors(IssueCollection, Vec<Word>),
    /// A law that is not proved, which holds while the file's key does and no law that reaches it is checked again.
    Laws(Box<CompiledFile>, IssueCollection),
}

/// A law file's last law check: the refusals of its laws, and the files those laws reached, which the check holds over
/// until one of them or the law file is analyzed again.
pub struct CheckedLaw {
    refusals: IssueCollection,
    reached: HashSet<FileId>,
}

impl CheckedLaw {
    /// The check of `law_file`'s laws that gave `refusals`, over the files `reach` says they reach.
    fn new(refusals: IssueCollection, reach: &Reach, law_file: FileId) -> Self {
        Self { refusals, reached: reach.files(law_file).iter().copied().collect() }
    }
}

/// What the next compile into a folder keeps of one file.
enum Record {
    Accepted(StoredFile),
    Refused(RefusedFile),
}

/// What [`CompiledFiles`] keeps of one file: its compiled file's key, the names of the reads its lowering made, which
/// the next compile fingerprints again to check the key, its inline forms, what its inputs depend on, as
/// [`LoweredUnit`] holds them, and what its compiled file holds beside its code, as [`stamps_hash`] hashes it. The
/// key's other reads come from the next compile's analysis, so the record holds none of them: with the declarations an
/// extension read, which every file reads, they grew with the project's files times the extension's reads.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CompiledFile {
    key: [u8; 16],
    /// Each library method whose body the file inlines, named as the library names the form it inlined, as
    /// `Reads::inlined` names it, with the fingerprint of the form the key read.
    inlined: Vec<Read>,
    /// Each method and lambda the file declares whose function type its key reads, with the fingerprint it read.
    function_types: Vec<Read>,
    forms: Vec<(Vec<u8>, InlineForm)>,
    namespace_classes: Vec<Word>,
    reaches_extension: bool,
    /// Each class the file runs as, as its lowering declared it, by its full PHP name.
    classes: Vec<Word>,
    /// Each global function the file's `[Export]` methods give, with the method it calls, as its lowering gave them.
    exports: Vec<(Word, Word)>,
    stamps: [u8; 16],
    /// The file's own inputs, beside the inputs of every file, each by its place in [`CompiledFiles::paths`], with
    /// whether the file reads it through its declarations, in path order. None for a refusal.
    inputs: Vec<(PathId, bool)>,
}

/// A [`CompiledFile`] of [`CompiledFiles`] with the bytes it was decoded from, none for one a compile made or changed. The
/// record stores each file as one byte string, the bincode of the compiled file, so a compile that keeps a file whose bytes
/// still hold writes them as they are and encodes only the files it made.
#[derive(Debug, Clone)]
struct StoredFile {
    file: CompiledFile,
    bytes: Option<Vec<u8>>,
}

impl StoredFile {
    /// A compiled file a compile made, whose bytes the record encodes when it is written.
    fn made(file: CompiledFile) -> Self {
        Self { file, bytes: None }
    }
}

impl std::ops::Deref for StoredFile {
    type Target = CompiledFile;

    fn deref(&self) -> &CompiledFile {
        &self.file
    }
}

impl Serialize for StoredFile {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match &self.bytes {
            Some(bytes) => serializer.serialize_bytes(bytes),
            None => serializer.serialize_bytes(
                &bincode::serde::encode_to_vec(&self.file, bincode::config::standard())
                    .map_err(serde::ser::Error::custom)?,
            ),
        }
    }
}

impl<'de> Deserialize<'de> for StoredFile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Bytes;

        impl serde::de::Visitor<'_> for Bytes {
            type Value = Vec<u8>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the bytes of a compiled file")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(bytes.to_vec())
            }

            fn visit_byte_buf<E>(self, bytes: Vec<u8>) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(bytes)
            }
        }

        let bytes = deserializer.deserialize_byte_buf(Bytes)?;
        let (file, _) =
            bincode::serde::decode_from_slice(&bytes, bincode::config::standard()).map_err(serde::de::Error::custom)?;

        Ok(Self { file, bytes: Some(bytes) })
    }
}

/// What the files' analysis read from other files, as [`IncrementalAnalysisService::reads`] gives it: the files whose
/// bodies each file read, once for every PHP# file what the extensions read, and the own reads of each file a step
/// asked for, which [`IncrementalAnalysisService::read_own`] builds.
struct ProjectReads {
    /// The file and the signature hash of each declaration, by its symbol.
    declarations: HashMap<SymbolIdentifier, (FileId, u64)>,
    /// The files whose bodies each file read.
    bodies: HashMap<FileId, HashSet<FileId>>,
    /// The own reads of each file a step asked for, each list in order.
    own: Mutex<HashMap<FileId, Reads>>,
    /// Each declaration the extensions read, with its ancestors, and the file that declares it, which every PHP# file
    /// reads but the declarations of its own.
    shared_signatures: Vec<(Read, FileId)>,
    /// Each set of names the extensions listed, which every PHP# file reads.
    shared_listed: Vec<Read>,
}

impl ProjectReads {
    /// The reads of `file`: its own, which [`IncrementalAnalysisService::read_own`] built, and for a PHP# file what the
    /// extensions read, but a declaration of its own.
    fn of(&self, file: &File) -> Reads {
        let mut reads = self.own.lock().unwrap_or_else(PoisonError::into_inner)[&file.id].clone();
        if Dialect::of(file).is_sharp() {
            reads.signatures.extend(
                self.shared_signatures.iter().filter(|(_, declarer)| *declarer != file.id).map(|(read, _)| *read),
            );
            reads.listed.extend(self.shared_listed.iter().copied());
        }

        reads
    }

    /// The fingerprint of what the extensions read, which every PHP# file's key reads.
    #[allow(clippy::little_endian_bytes)]
    fn shared(&self) -> u64 {
        let mut bytes = Vec::new();
        for (read, declarer) in &self.shared_signatures {
            bytes.extend(read.name.as_bytes());
            bytes.extend(read.fingerprint.to_le_bytes());
            bytes.extend(declarer.as_u64().to_le_bytes());
        }
        for read in &self.shared_listed {
            bytes.extend(read.name.as_bytes());
            bytes.extend(read.fingerprint.to_le_bytes());
        }

        xxh3_64(&bytes)
    }
}

/// The fingerprint of what every PHP# file's key reads beside its own reads, as a compile into a folder computed its
/// keys against: what the extensions read. A compile computes the key of a file only when the analysis ran it again,
/// this changed, or a library form or function type its record names changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct KeyInputs {
    shared: u64,
}

/// The read of a set of names `listing` listed, fingerprinted by the answer its read got, never one taken now, after
/// an edit.
fn answered((listing, answer): (&Listing, &u64)) -> Read {
    Read { name: word(listing_name(listing)), fingerprint: *answer }
}

/// The file of a reference's `origin`: the file a symbol's class is declared in, by `declarations`, or the file itself.
fn origin_file(declarations: &HashMap<SymbolIdentifier, (FileId, u64)>, origin: ReferenceOrigin) -> Option<FileId> {
    match origin {
        ReferenceOrigin::Symbol(symbol) => declarations.get(&(symbol.0, empty_word())).map(|(file_id, _)| *file_id),
        ReferenceOrigin::File(name) => Some(FileId::new(name.as_bytes())),
    }
}

/// The read of the library form `name`, fingerprinted as `forms` holds it now.
fn form_read(forms: &HashMap<Vec<u8>, u64>, name: Word) -> Read {
    Read { name, fingerprint: forms.get(name.as_bytes()).copied().unwrap_or(0) }
}

impl CompiledFiles {
    /// The bytes [`Self::decode`] reads back: `checker`, the build ID of the checker that compiled the files, the hash of
    /// the `configuration` they were compiled with, then the files.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when the files do not encode.
    pub fn encode(&self, checker: [u8; 16], configuration: [u8; 16]) -> Result<Vec<u8>, OrchestratorError> {
        let mut bytes = compiled_with(checker, configuration);
        bytes.extend(bincode::serde::encode_to_vec(self, bincode::config::standard()).map_err(|error| {
            OrchestratorError::General(format!("The record of the compiled files does not encode: {error}."))
        })?);

        Ok(bytes)
    }

    /// Makes [`Self::paths`] each path a file of [`Self::files`] or [`Self::every_file`] names, by the compile's id in
    /// `stamps`, which holds its stamp, in byte order, with the hash of the declarations a file reads through it that
    /// `declared` holds, and makes each of them name its paths by their places there.
    fn place_paths(
        &mut self,
        stamps: &HashMap<PathId, Input>,
        declared: &HashMap<PathId, [u8; 16]>,
        last: &[RecordedPath],
    ) {
        let mut named: Vec<bool> = Vec::new();
        let own = self.files.values().flat_map(|stored| &stored.file.inputs).map(|(id, _)| id);
        for id in own.chain(&self.every_file) {
            let id = *id as usize;
            if named.len() <= id {
                named.resize(id + 1, false);
            }
            named[id] = true;
        }
        let mut places = vec![PathId::MAX; named.len()];
        for (id, _) in named.into_iter().enumerate().filter(|(_, named)| *named) {
            let id = PathId::try_from(id).unwrap_or(PathId::MAX);
            let Input { path, size, mtime_ns, hash, .. } = stamps[&id].clone();
            let declarations_hash = declared.get(&id).copied().unwrap_or_default();
            places[id as usize] = PathId::try_from(self.paths.len()).unwrap_or(PathId::MAX);
            self.paths.push(RecordedPath { path, size, mtime_ns, hash, declarations_hash });
        }
        let own = self.files.values_mut().flat_map(|stored| &mut stored.file.inputs).map(|(id, _)| id);
        for id in own.chain(&mut self.every_file) {
            *id = places[*id as usize];
        }
        // A file's bytes name its inputs by their places, which hold only while `last`'s paths are these paths in this order.
        if self.paths.len() != last.len()
            || self.paths.iter().zip(last).any(|(path, recorded)| path.path != recorded.path)
        {
            for stored in self.files.values_mut() {
                stored.bytes = None;
            }
        }
    }

    /// Every input the compiled files of `kept` name in their headers, each once, from [`Self::paths`]: each path with
    /// the stamp it holds there, and the hash of the declarations a file reads through it, or all zero where a file
    /// counts it by its stamp, as the header names it. The inputs every file reads, which [`Self::every_file_inputs`]
    /// gives, are among them only where a kept file names one itself.
    pub fn inputs(&self, kept: impl IntoIterator<Item = FileId>) -> Vec<Input> {
        let kept: HashSet<FileId> = kept.into_iter().collect();
        // Whether a kept file names each path by its stamp, then through its declarations.
        let mut named = vec![[false; 2]; self.paths.len()];
        let files = self.files.iter().filter(|(name, _)| kept.contains(&FileId::new(name)));
        for (place, by_declarations) in files.flat_map(|(_, file)| &file.inputs) {
            if let Some(named) = named.get_mut(*place as usize) {
                named[usize::from(*by_declarations)] = true;
            }
        }
        let mut inputs = Vec::new();
        for (named, recorded) in named.into_iter().zip(&self.paths) {
            for by_declarations in [false, true].into_iter().filter(|by| named[usize::from(*by)]) {
                let declarations_hash = if by_declarations { recorded.declarations_hash } else { [0; 16] };
                let RecordedPath { path, size, mtime_ns, hash, .. } = recorded.clone();
                inputs.push(Input { path, size, mtime_ns, hash, declarations_hash });
            }
        }

        inputs
    }

    /// The inputs every compiled file reads beside its own, `composer.lock` included, each with the stamp it holds,
    /// as the generation's inputs list names them first.
    #[must_use]
    pub fn every_file_inputs(&self) -> Vec<Input> {
        self.every_file
            .iter()
            .filter_map(|place| self.paths.get(*place as usize))
            .map(|RecordedPath { path, size, mtime_ns, hash, .. }| Input {
                path: path.clone(),
                size: *size,
                mtime_ns: *mtime_ns,
                hash: *hash,
                declarations_hash: [0; 16],
            })
            .collect()
    }

    /// Each class a file of these runs as, and each class-like a refused file declares, by its full PHP name, with the
    /// name of the `.sharp` file that declares it, in file name order, accepted files first.
    pub fn classes(&self) -> impl Iterator<Item = (Word, &[u8])> {
        let accepted = self.files.iter().map(|(name, file)| (name, file.classes.as_slice()));
        let refused = self.refused.iter().map(|(name, refused)| match refused {
            RefusedFile::Errors(_, classes) => (name, classes.as_slice()),
            RefusedFile::Laws(file, _) => (name, file.classes.as_slice()),
        });

        accepted.chain(refused).flat_map(|(name, classes)| classes.iter().map(move |class| (*class, name.as_slice())))
    }

    /// Each global function a file of these exports, spec section 23, with the static method it calls,
    /// `App\Auth::redirect`, in file name order.
    pub fn exports(&self) -> impl Iterator<Item = (Word, Word)> {
        self.files.values().flat_map(|file| file.exports.iter().copied())
    }

    /// Forgets each refusal of a law, as a compile whose laws' check ended a law on what no record holds keeps them, so
    /// the next compile checks those laws again.
    pub fn forget_law_refusals(&mut self) {
        self.refused.retain(|_, refused| matches!(refused, RefusedFile::Errors(..)));
    }

    /// Forgets each of `files`, its compiled file and its refusal, as a compile into the folder that wrote them since
    /// this record was taken keeps them, so the next compile lowers each of them again.
    pub fn forget_files(&mut self, files: impl IntoIterator<Item = FileId>) {
        let files: HashSet<FileId> = files.into_iter().collect();
        self.files.retain(|name, _| !files.contains(&FileId::new(name)));
        self.refused.retain(|name, _| !files.contains(&FileId::new(name)));
    }

    /// The files `bytes` hold, or none when a checker build other than `checker` or another `configuration` compiled
    /// them or they hold no record, so every file compiles again.
    #[must_use]
    pub fn decode(bytes: &[u8], checker: [u8; 16], configuration: [u8; 16]) -> Self {
        bytes
            .strip_prefix(compiled_with(checker, configuration).as_slice())
            .and_then(|record| bincode::serde::decode_from_slice(record, bincode::config::standard()).ok())
            .map(|(files, _)| files)
            .unwrap_or_default()
    }
}

/// What the record of the compiled files starts with: the build ID `checker` and the hash of the `configuration`.
fn compiled_with(checker: [u8; 16], configuration: [u8; 16]) -> Vec<u8> {
    let mut bytes = checker.to_vec();
    bytes.extend(configuration);

    bytes
}

/// The place of an input's workspace path in its compile's [`InputNames`], which follows the byte order of the paths, so
/// two ids compare as their paths do.
type PathId = u32;

/// An input of a compiled file by its path's [`PathId`], with the hash of the declarations the compiled file reads
/// there, spec section 27, or all zero for an input that holds while its stamp does.
type InputPath = (PathId, [u8; 16]);

/// The stamp `stamp` gives each of `paths`, each by its id, taken at once, or an all-zero stamp where no file is. The
/// first path in order that can't be stamped fails them all.
fn stamp_each(
    stamp: &(impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync),
    paths: Vec<(PathId, &[u8])>,
) -> Result<HashMap<PathId, Input>, DatabaseError> {
    let stamped: Vec<Result<Option<Input>, DatabaseError>> = paths.par_iter().map(|(_, path)| stamp(path)).collect();

    paths
        .into_iter()
        .zip(stamped)
        .map(|((id, path), input)| {
            let absent =
                || Input { path: path.to_vec(), size: 0, mtime_ns: 0, hash: [0; 16], declarations_hash: [0; 16] };

            Ok((id, input?.unwrap_or_else(absent)))
        })
        .collect()
}

/// A file's own inputs as [`CompiledFile::inputs`] holds them: each of `paths` by its id, with whether the file reads it
/// through declarations.
fn own_inputs(paths: &[InputPath]) -> Vec<(PathId, bool)> {
    paths.iter().map(|(id, declarations_hash)| (*id, *declarations_hash != [0; 16])).collect()
}

/// Sorts `paths`, each a path's id and its declarations hash, and keeps one of each path: the one that keeps its stamp
/// alone when another rule also names it, since an all-zero hash sorts first.
fn in_path_order(paths: &mut Vec<InputPath>) {
    paths.sort_unstable();
    paths.dedup_by(|later, first| later.0 == first.0);
}

/// The workspace path of each input one compile's compiled files name, each once, by the id [`InputNames::ordered`]
/// gives it.
#[derive(Default)]
struct InputNames<'names> {
    ids: HashMap<Cow<'names, [u8]>, PathId>,
}

impl<'names> InputNames<'names> {
    /// The id of `path`, which a later [`Self::ordered`] moves to its place in byte order.
    fn id(&mut self, path: Cow<'names, [u8]>) -> PathId {
        let next = PathId::try_from(self.ids.len()).unwrap_or(PathId::MAX);

        *self.ids.entry(path).or_insert(next)
    }

    /// Each path in byte order, and, at each id [`Self::id`] gave, the id of that path's place among them.
    fn ordered(self) -> (Vec<Cow<'names, [u8]>>, Vec<PathId>) {
        let mut paths: Vec<_> = self.ids.into_iter().collect();
        paths.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        let mut places = vec![0; paths.len()];
        let mut names = Vec::with_capacity(paths.len());
        for (place, (path, id)) in paths.into_iter().enumerate() {
            places[id as usize] = PathId::try_from(place).unwrap_or(PathId::MAX);
            names.push(path);
        }

        (names, places)
    }
}

/// The hash of what a compiled file holds beside its code that decides whether the engine runs it: the
/// `declarations_hash` of its source and each of its `inputs` in their order. An input
/// that names the hash of an import's declarations counts by that hash alone, since the engine keeps the compiled file
/// current while the import's compiled file names it, whatever stamp the import has. A compile keeps a compiled file
/// unread while this hash holds.
#[allow(clippy::little_endian_bytes)]
fn stamps_hash(declarations_hash: [u8; 16], inputs: &[Input]) -> [u8; 16] {
    let mut bytes = declarations_hash.to_vec();
    for Input { path, size, mtime_ns, hash, declarations_hash } in inputs {
        bytes.extend((path.len() as u64).to_le_bytes());
        bytes.extend(path);
        if *declarations_hash == [0; 16] {
            bytes.push(0);
            bytes.extend(size.to_le_bytes());
            bytes.extend(mtime_ns.to_le_bytes());
            bytes.extend(hash);
        } else {
            bytes.push(1);
            bytes.extend(declarations_hash);
        }
    }

    source_hash(&bytes)
}

/// A PHP# listener, spec section 15: a method with an `on` clause, which the engine runs when an event it lists is
/// raised.
#[derive(Debug)]
pub struct Listener {
    /// The file that declares it.
    pub file_id: FileId,
    /// The fully qualified name of its class.
    pub class: Word,
    pub method: Word,
    /// The types its `on` clause lists, in their written order: each by its fully qualified name, and a generic event
    /// with its type arguments in the type text the engine reads, as `App.Saved<App.Order>`.
    pub events: Vec<String>,
    /// Whether it takes the event as its parameter.
    pub takes_event: bool,
}

/// An `extern` line that gives a plain PHP class, method or function attributes, spec section 29, which the engine gives
/// it when reflection reads its attributes.
#[derive(Debug, PartialEq, Eq)]
pub struct ExternAttributes {
    /// The file that declares the line.
    pub file_id: FileId,
    /// The workspace-relative name of that file.
    pub file: Word,
    /// What the line declares, in lowercase, as PHP looks it up: a class's fully qualified name, `class::method` for
    /// a method, and `function()` for a function.
    pub declaration: Word,
}

/// The effects an `extern` line declares for a plain PHP class or method, spec section 29, which
/// `Method.createDelegate` holds a plain PHP method to, spec section 25.
#[derive(Debug, PartialEq, Eq)]
pub struct ExternEffects {
    /// What the line declares, keyed as [`ExternAttributes::declaration`] is.
    pub declaration: Word,
    /// The dotted full name of each effect its `uses` lists, none for a line that declares its target pure, and `None`
    /// for a line that says `uses any`, whose target may have every effect.
    pub effects: Option<Vec<String>>,
}

/// A family, spec section 10: a sealed interface, abstract class or enum marked `[Tag]`, whose `parse` and `withTag`
/// the engine answers by finding the variant its input names.
///
/// A machine that stores as its case's value, spec section 20.2, is one too, whose `withTag` and `tag()` read its cases
/// by their values.
#[derive(Debug, PartialEq, Eq)]
pub struct Family {
    /// The file that declares it.
    pub file_id: FileId,
    /// The fully qualified name of the family.
    pub class: Word,
    /// The key its `[Tag]` names, whose value is a variant's name, and empty for a machine that stores as its value.
    pub key: Word,
    /// Each variant's name, as its `[Key]` or its case's value gives it, with the fully qualified name of its class, in
    /// the order of names.
    pub variants: Vec<(Word, Word)>,
}

/// A base or environment module the listener table records, spec section 32, which the engine reads for a class of its
/// namespace or of a namespace below it, wherever the class's file is.
#[derive(Debug, PartialEq, Eq)]
pub struct RecordedModule {
    /// The full name of the namespace it serves, in lowercase.
    pub namespace: Word,
    /// The environment `SHARP_ENV` picks it for, as in `Production`, or `None` for a base module.
    pub environment: Option<Word>,
    /// The workspace-relative name of its file.
    pub file: Word,
}

/// The name the listener table gives what an `extern` line declares, as PHP looks it up: a class's fully qualified
/// name, `class::method` for a method, and `function()` for a function, from its lowercase key in the codebase.
fn extern_key((class, member): (Word, Word)) -> Word {
    match (class, member) {
        (class, member) if member.is_empty() => class,
        (class, function) if class.is_empty() => word(format!("{function}()")),
        (class, method) => word(format!("{class}::{method}")),
    }
}

impl IncrementalAnalysisService {
    /// The law reach of the analysis the service holds, whose declarations are named `declarations`, as
    /// [`IncrementalAnalysisService::answered`] gives it: a walk of [`Reach::new`] reads the declarations and the
    /// native references alone.
    fn reach(&mut self, declarations: ObjectId) -> Arc<Reach> {
        let held = self.answered(
            declarations,
            self.reach.as_ref(),
            |store| store.reach,
            Vec::new(),
            || {
                #[cfg(test)]
                self.reach_walks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                Reach::new(&self.codebase, &self.native_symbol_references)
            },
        );
        let reach = Arc::clone(&held.answer);
        self.reach = Some(held);

        reach
    }

    /// The symbols the plugins that register a provider read in the last analysis, as `code_reads` gives them, in
    /// byte order.
    fn plugin_reads(&self) -> Vec<SymbolIdentifier> {
        let mut reads: Vec<SymbolIdentifier> =
            super::code_reads(&self.file_states, &self.pass_reads).symbols.keys().map(|read| read.symbol).collect();
        reads.sort_unstable_by(|(class, member), (other_class, other_member)| {
            (class.as_bytes(), member.as_bytes()).cmp(&(other_class.as_bytes(), other_member.as_bytes()))
        });
        reads.dedup();

        reads
    }

    /// The bytes of [`Self::plugin_reads`], each name after its length, as the name of the [`ReachedFiles`] holds
    /// them.
    #[allow(clippy::little_endian_bytes)]
    pub(super) fn plugin_reads_name(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for name in self.plugin_reads().iter().flat_map(|(class, member)| [class, member]) {
            bytes.extend(u32::try_from(name.len()).unwrap_or(u32::MAX).to_le_bytes());
            bytes.extend(name.as_bytes());
        }

        bytes
    }

    /// The files the cascade walk reaches from each file of the analysis the service holds, whose declarations are
    /// named `declarations`, and from the plugins' reads, as [`IncrementalAnalysisService::answered`] gives them: the
    /// walk reads the declarations, the native references and the plugins' reads alone.
    fn cascade(&self, declarations: ObjectId) -> super::Held<ReachedFiles> {
        self.answered(
            declarations,
            self.reached_files.as_ref(),
            |store| store.reached_files,
            self.plugin_reads_name(),
            || {
                #[cfg(test)]
                self.cascade_walks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                ReachedFiles::walked(self)
            },
        )
    }

    /// Every `extern` line of the last analysis that gives a class, a method or a function attributes, by what it
    /// declares, then by the file.
    #[must_use]
    pub fn extern_attributes(&self) -> Vec<ExternAttributes> {
        let mut lines: Vec<ExternAttributes> = self
            .codebase
            .externs
            .values()
            .flatten()
            .filter(|line| !line.attributes.is_empty())
            .filter_map(|line| {
                let declaration = extern_key(self.codebase.extern_declaration(line)?);

                Some(ExternAttributes { file_id: line.span.file_id, file: line.file, declaration })
            })
            .collect();
        lines.sort_by(|a, b| {
            (a.declaration.as_bytes(), a.file.as_bytes()).cmp(&(b.declaration.as_bytes(), b.file.as_bytes()))
        });

        lines
    }

    /// The effects of each plain PHP class and method an `extern` line of the last analysis declares, by what it
    /// declares: the first line's, as a call's effects take them, spec section 29, `uses any` included, so a method's
    /// own `uses any` line overrides its class's line at run time as it does in the checker. A function's are left out,
    /// since reflection gives no function a `Method`.
    #[must_use]
    pub fn extern_effects(&self) -> Vec<ExternEffects> {
        let mut declared: Vec<ExternEffects> = self
            .codebase
            .externs
            .values()
            .filter_map(|lines| {
                let line = lines.first()?;
                let target = self.codebase.extern_declaration(line).filter(|(class, _)| !class.is_empty())?;
                let declaration = extern_key(target);
                let effects = (!line.uses_any).then(|| {
                    line.effects
                        .iter()
                        .map(|effect| {
                            let name =
                                self.codebase.get_class_like(*effect).map_or(*effect, |class| class.original_name);

                            name.as_str_lossy().trim_start_matches('\\').replace('\\', ".")
                        })
                        .collect()
                });

                Some(ExternEffects { declaration, effects })
            })
            .collect();
        declared.sort_by(|a, b| a.declaration.as_bytes().cmp(b.declaration.as_bytes()));

        declared
    }

    /// Every PHP# listener of the last analysis, in the order the engine runs them: by its class's full name, then by
    /// its place in its class.
    #[must_use]
    pub fn listeners(&self) -> Vec<Listener> {
        let mut listeners: Vec<(Word, u32, Listener)> = self
            .codebase
            .listener_rows()
            .iter()
            .filter_map(|((class, _), method)| {
                let class = self.codebase.class_like_rows().get(class)?;
                let events = method
                    .listens
                    .iter()
                    .filter_map(|listed| {
                        let named = listed.get_single_named_object()?;

                        Some(match named.type_parameters {
                            Some(_) => type_text(listed, &self.codebase),
                            None => self
                                .codebase
                                .get_class_like(named.name)
                                .map_or(named.name, |event| event.original_name)
                                .to_string(),
                        })
                    })
                    .collect();

                Some((
                    class.name,
                    method.span.start.offset,
                    Listener {
                        file_id: method.span.file_id,
                        class: class.original_name,
                        method: method.original_name,
                        events,
                        takes_event: method.takes_event,
                    },
                ))
            })
            .collect();
        listeners.sort_unstable_by(|(a, a_offset, _), (b, b_offset, _)| {
            a.as_bytes().cmp(b.as_bytes()).then(a_offset.cmp(b_offset))
        });

        listeners.into_iter().map(|(_, _, listener)| listener).collect()
    }

    /// Every PHP# family of the last analysis, spec section 10, and every machine that stores as its case's value,
    /// spec section 20.2, by its full name, with each variant that gives its name, which the analyzer requires of
    /// every variant.
    #[must_use]
    pub fn families(&self) -> Vec<Family> {
        let rows = self.codebase.class_like_rows();
        let mut families: Vec<Family> = rows
            .iter()
            .filter(|(_, row)| row.flags.is_sharp())
            .filter_map(|(name, family)| {
                let key = family.tag_key().or_else(|| family.stores_as_value().then(mago_word::empty_word))?;
                let mut variants: Vec<(Option<Word>, Word, Word)> = self
                    .codebase
                    .all_class_like_descendants
                    .get(name)
                    .into_iter()
                    .flatten()
                    .filter_map(|descendant| rows.get(descendant))
                    .filter(|variant| variant.flags.is_sharp() && variant.is_variant_kind)
                    .map(|variant| (variant.variant_name(), variant.name, variant.original_name))
                    .collect();
                variants.sort_by(|(a, a_class, _), (b, b_class, _)| {
                    a.as_ref()
                        .map(Word::as_bytes)
                        .cmp(&b.as_ref().map(Word::as_bytes))
                        .then(a_class.as_bytes().cmp(b_class.as_bytes()))
                });
                let variants =
                    variants.into_iter().filter_map(|(name, _, original_name)| Some((name?, original_name))).collect();

                Some(Family { file_id: family.file_id, class: family.original_name, key, variants })
            })
            .collect();
        families.sort_by(|a, b| a.class.as_bytes().cmp(b.class.as_bytes()));

        families
    }

    /// The namespace, in lowercase, of the app's modules whose binding of the dispatcher serves the whole app, spec
    /// section 15: the one namespace `top_dispatcher_namespaces` gives. `None` when no app module binds it, and the
    /// standard library's binding serves, and when two namespaces tie, which the analyzer refuses.
    #[must_use]
    pub fn dispatcher_namespace(&self) -> Option<Word> {
        let [namespace] = top_dispatcher_namespaces(&self.codebase.modules, &self.codebase)[..] else {
            return None;
        };

        Some(namespace)
    }

    /// Every base and environment module of the last analysis but the standard library's, which the library's
    /// autoloader reads, by namespace, then by environment, then by file. A test module is left out: its test file
    /// hands the container its bindings while a test of the file runs.
    #[must_use]
    pub fn modules(&self) -> Vec<RecordedModule> {
        let mut modules: Vec<RecordedModule> = self
            .codebase
            .modules
            .iter()
            .filter(|module| module.namespace.as_bytes() != STANDARD_LIBRARY_NAMESPACE.as_bytes())
            .filter_map(|module| {
                let environment = match module.kind {
                    ModuleKind::Base => None,
                    ModuleKind::Environment(environment) => Some(environment),
                    ModuleKind::Test => return None,
                };

                Some(RecordedModule { namespace: module.namespace, environment, file: module.file })
            })
            .collect();
        modules.sort_by(|a, b| {
            (a.namespace.as_bytes(), a.environment.as_ref().map(Word::as_bytes), a.file.as_bytes()).cmp(&(
                b.namespace.as_bytes(),
                b.environment.as_ref().map(Word::as_bytes),
                b.file.as_bytes(),
            ))
        });
        modules.dedup();

        modules
    }

    /// For each of `files`, the source files other than it whose signature edit makes the warm path re-analyze it, as
    /// the cascade over the last analysis's references finds them.
    #[must_use]
    pub fn files_reaching(&self, files: &[FileId]) -> Vec<HashSet<FileId>> {
        let dependencies = Dependencies::new(self, self.declarations_name());

        files.iter().map(|file_id| dependencies.reached_by(*file_id)).collect()
    }

    /// Compiles each `.sharp` file of the last analysis, in file name order, then refuses each plain PHP file whose
    /// class the engine would refuse to link, as [`Self::unlinkable_plain_php_classes`] finds them. Gives each
    /// compilation, and the [`CompiledFiles`] the next compile keeps files by, of `folder` and of `hosts`.
    ///
    /// A file is accepted when the analysis reported no error-level issue in it. The standard library's files, those
    /// `File::is_standard_library` marks, lower first, and the others inline their forms.
    ///
    /// A file a folder's `last`, the last compile's [`CompiledFiles`], holds whose key holds keeps its compiled file,
    /// which its `compiled` gives, or none when no file is there: it is neither analyzed again, lowered nor translated,
    /// and only its inputs' stamps and the standard library are written anew. Its key holds while its source is the one
    /// the key hashes, and the declarations, inferred returns and sets of names it read, the library forms it inlined
    /// and the effects of its function types have the fingerprints the key hashes, as [`unit::is_stale`] checks it.
    /// Every other file is analyzed, lowered and translated again.
    ///
    /// A folder's `intact` vouches that a file's compiled file is the one the last compile wrote, as its caller knows
    /// from the file's status. Such a file whose key holds is read only when a stamp its compiled file holds changed, so
    /// a compile that changes neither leaves it [`Compilation::Kept`], unread.
    ///
    /// An accepted file's inputs are its own source, `composer.lock`, and each file outside `vendor/` whose edit makes
    /// the warm path re-analyze it and can change its code: each file whose signature edit reaches it through the
    /// cascade or reaches a symbol a plugin that registers a provider read, each file that declares a class alias its
    /// code reaches, and along a chain of aliases each file that declares the next alias and the class at its end, each
    /// file that declares a patch, and each file that declares a method whose return it reads from that method's body or
    /// a body its calls reach, whose effects its functions' types list, along every chain of such returns and calls,
    /// with that file's own inputs. A set of names its analysis or such a plugin listed enters its key by the hash of
    /// the answer, and names no input. What a plugin with no provider read decides only which issues the analysis
    /// reports, never the code, so it enters the key and no input.
    ///
    /// Spec section 27: such an input that is a `.sharp` file of the workspace, other than the file itself and a source
    /// its laws reach, names the hash of its declarations beside its stamp, so the engine and the next compile count it
    /// by that hash: a body edit to it changes no other compiled file, since the key holds what the file read of its
    /// bodies. A file that states an `extern` line or whose signature holds no declaration keeps its stamp alone.
    ///
    /// A file that states a law also lists every source its laws reach. A file outside `vendor/` also lists the module
    /// files its check reads, by the namespaces they serve, whether or not a file is at each, as
    /// [`Self::module_inputs`] gives them: the modules whose `imports` line limits what it imports, and for a file that
    /// declares a module, a listener or a program, the modules its check resolves services through.
    ///
    /// The laws of a file are checked again when the file or a file its laws reach is lowered again, and the files they
    /// reach that keep their compiled file are translated without being lowered. `check` gets those translations,
    /// `reach`, and each file the analysis reported an error in, whether or not its errors refuse it, as
    /// [`Self::law_refusals`] reads them, and returns the issues of each file whose law is not proved, which refuse that
    /// file whatever ignore entry or baseline the analysis honors.
    ///
    /// `stamp` gives the size, modification time and hash of the file at a workspace-relative path, or none when no
    /// file is there. It is called once per input, from several threads at once. An input no file is at is stored
    /// absent: its size, modification time and hash are all zero. No file has that stamp, because the hash of an empty
    /// file is not zero.
    ///
    /// `standard_library` is the standard library the project compiles against, which the generation's header names, and
    /// the record keeps it.
    ///
    /// `refusing` keeps, of the error-level issues the analysis reported, those that refuse their file: the ones no
    /// `ignore` entry or baseline entry hides for `mago compile`, or none for the compile the extension hosts load the
    /// project's classes from. A file whose errors refuse nothing lowers as far as its code allows, as `tsc` emits
    /// despite type errors, and a file whose lowering fails on them is refused with them.
    ///
    /// `hosts`, when given, is the folder the extension hosts load the project's classes from, which the same compile
    /// fills: no error and no law refuses a file there, as for the compile whose `refusing` keeps none. A file both
    /// folders lower the same, one neither refuses that inlines the same forms in both, is lowered once.
    ///
    /// Each folder's `write` takes the bytes of each compiled file the folder accepts as soon as they are made, once the
    /// laws are checked, so a compile that fails after that may have written some of them.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, when re-analyzing a file fails, or when `compiled`,
    /// `stamp` or `check` fails.
    #[allow(clippy::too_many_arguments)]
    pub fn compile<'folder, Written>(
        &mut self,
        folder: Folder<'folder, Written>,
        hosts: Option<Folder<'folder, Written>>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
        standard_library: &Library,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<(Compiled<Written>, Option<Compiled<Written>>), OrchestratorError>
    where
        Written: Send,
    {
        if !self.initialized {
            return Err(OrchestratorError::General("analyze() must be called before compile()".to_string()));
        }

        let lowering = Phase::start("lowering");
        let files = self.sharp_files();
        let (errors, unrefused) = self.errors(refusing);
        let errored: HashSet<FileId> = errors.keys().chain(unrefused.keys()).copied().collect();
        // Spec section 27: a type error refuses no file in the hosts' folder, which lowers its code as written, and a
        // file that doesn't lower is refused by the errors that say so alone.
        let mut hosts = hosts.map(|hosts| Target::new(hosts, lowering_refusals(&errors)));
        let mut first = Target::new(folder, errors);
        let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let (library, rest): (Vec<_>, Vec<_>) = files.iter().partition(|file| file.is_standard_library);
        let declarations = self.declarations_name();
        let reach = self.reach(declarations);
        let effects = self.effects_over(declarations);
        let reads = self.reads(effects);
        let mut lowerings: Vec<Lowering> = Vec::new();

        // A library file inlines no form, so whether it keeps its compiled file needs none, and the files that keep
        // theirs give the forms the others' lowering and keys read.
        let no_forms = InlineForms::default();
        for target in std::iter::once(&mut first).chain(hosts.as_mut()) {
            self.keep(target, &library, &reads, &HashMap::default(), effects)?;
        }
        self.lower_into(&mut first, &library, None, &no_forms, &reach, effects, session.as_ref(), &mut lowerings)?;
        if let Some(hosts) = hosts.as_mut() {
            let lowered = Some(&first);
            self.lower_into(hosts, &library, lowered, &no_forms, &reach, effects, session.as_ref(), &mut lowerings)?;
        }
        let forms = self.and_codex_forms(first.library_forms(&library, &lowerings));
        let fingerprints = fingerprints_of(&forms);
        let hosts_forms = hosts.as_ref().map(|hosts| self.and_codex_forms(hosts.library_forms(&library, &lowerings)));
        let hosts_fingerprints = hosts_forms.as_deref().map(fingerprints_of);
        let forms: InlineForms = forms.into_iter().collect();
        self.keep(&mut first, &rest, &reads, &fingerprints, effects)?;
        self.lower_into(&mut first, &rest, None, &forms, &reach, effects, session.as_ref(), &mut lowerings)?;
        if let (Some(hosts), Some(hosts_forms), Some(hosts_fingerprints)) =
            (hosts.as_mut(), hosts_forms, hosts_fingerprints)
        {
            self.keep(hosts, &rest, &reads, &hosts_fingerprints, effects)?;
            // A file lowers the same for both folders when it inlines the same forms in both.
            let lowered = (hosts_fingerprints == fingerprints).then_some(&first);
            let hosts_forms: InlineForms = hosts_forms.into_iter().collect();
            self.lower_into(hosts, &rest, lowered, &hosts_forms, &reach, effects, session.as_ref(), &mut lowerings)?;
        }
        // The laws of a file are checked again when it or a file they reach was lowered again, with each file they reach
        // that kept its compiled file translated beside them. A file that kept the refusal of a law checked again is
        // lowered for that check, which may reach the laws of more files.
        let (lowered_again, rechecked) = loop {
            let lowered_again: HashSet<FileId> = first.lowered.keys().copied().collect();
            let rechecked: HashSet<FileId> = reach
                .law_files()
                .map(|law_file| reach.files(law_file))
                .filter(|reached| reached.iter().any(|file_id| lowered_again.contains(file_id)))
                .flatten()
                .copied()
                .collect();
            let refusals_checked_again: Vec<&Arc<File>> = rest
                .iter()
                .filter(|file| {
                    rechecked.contains(&file.id)
                        && matches!(first.kept_refusals.get(&file.id), Some(RefusedFile::Laws(..)))
                })
                .copied()
                .collect();
            if refusals_checked_again.is_empty() {
                break (lowered_again, rechecked);
            }
            for file in &refusals_checked_again {
                first.kept_refusals.remove(&file.id);
            }
            self.lower_into(
                &mut first,
                &refusals_checked_again,
                None,
                &forms,
                &reach,
                effects,
                session.as_ref(),
                &mut lowerings,
            )?;
        };
        lowering.end();

        let laws = Phase::start("laws");
        let translated_only: Vec<&Arc<File>> =
            files.iter().filter(|file| rechecked.contains(&file.id) && first.kept.contains_key(&file.id)).collect();
        let refusals = &first.errors;
        let translation = Phase::start("translation");
        let translated =
            self.checked_all(&translated_only, &forms, refusals, effects, session.as_ref(), |checked, _, _| {
                translate(checked, &reach, &self.codebase)
            })?;
        translation.end();
        tracing::debug!(
            "Kept the compiled file of {} PHP# files, lowered {} again, and translated {} more for the laws that reach them. \
             Kept the refusal of {} more.",
            first.kept.len(),
            lowered_again.len(),
            translated_only.len(),
            first.kept_refusals.len(),
        );
        // Past the laws' translation only `law_refusals` reads what the analysis gave the lowering, of each file a law
        // reaches, until the next analysis replaces it all, so every other file's goes before the compile stamps and
        // writes.
        let (_, reached_by_laws) = self.law_reach(&reach);
        for (file_id, state) in &mut self.file_states {
            if !reached_by_laws.contains(file_id) && state.lowering_input.is_some() {
                state.release_lowering_input();
            }
        }
        // A file the last analysis kept no lowering input for is analyzed again against the codebase that analysis saw,
        // so it sends the provider requests that analysis sent, and every read their answers rest on is one the
        // analysis already holds.
        debug_assert!(
            session.as_ref().is_none_or(|session| {
                let lowering = session.take_reads();
                let held = super::code_reads(&self.file_states, &self.pass_reads);
                let held_issues = super::extension_reads(&self.file_states, &self.pass_reads);
                lowering
                    .files
                    .values()
                    .chain([&lowering.before_analysis])
                    .all(|reads| held.includes(&reads.code) && held_issues.includes(&reads.issues))
            }),
            "lowering read the codebase where the analysis it follows did not"
        );
        let mut translations: Vec<Arc<Translation>> = library
            .iter()
            .chain(&rest)
            .filter_map(|file| first.lowered.get(&file.id))
            .filter_map(|lowering| lowerings[*lowering].1.take())
            .map(Arc::new)
            .collect();
        translations.extend(translated.into_iter().filter_map(Result::ok).map(Arc::new));
        // The codex's translations are the library's declarations a law takes, so only a law checked again reads them.
        if !rechecked.is_empty() {
            translations.extend(self.codex_translations()?);
        }
        let refused = check(translations, &reach, &errored)
            .map_err(|error| OrchestratorError::General(format!("The laws could not be checked: {error}.")))?;
        // Each law file's check: this one's for a law file whose laws were checked again, and its kept refusal for the
        // rest, which [`Self::law_refusals`] answers from until a file it reaches is analyzed again.
        let (law_files, _) = self.law_reach(&reach);
        self.checked_laws = law_files
            .into_iter()
            .map(|law_file| {
                let checked_again = reach.files(law_file).iter().any(|file_id| lowered_again.contains(file_id));
                let refusals = match first.kept_refusals.get(&law_file) {
                    _ if checked_again => refused.get(&law_file).cloned().unwrap_or_default(),
                    Some(RefusedFile::Laws(_, issues)) => issues.clone(),
                    _ => IssueCollection::default(),
                };
                (law_file, CheckedLaw::new(refusals, &reach, law_file))
            })
            .collect();
        laws.end();

        let inputs = Phase::start("inputs");
        let read_by_every_file: HashSet<FileId> =
            self.database.files().filter(|file| file.file_type.is_patch()).map(|file| file.id).collect();
        self.reached_files = Some(self.cascade(declarations));
        let mut dependencies = Dependencies::new(self, declarations);
        // A method whose return comes from its body can return another such method's return, and a body has the
        // effects of each body it calls, so a file's inputs close over the files whose bodies it reads.
        dependencies.follow_bodies(&files.iter().map(|file| file.id).collect::<Vec<FileId>>(), &reads.bodies);
        let modules = self.module_files();
        let mut folder_files: HashMap<&[u8], Vec<&[u8]>> = HashMap::default();
        for file in &files {
            folder_files.entry(folder_of(&file.name)).or_default().push(&file.name);
        }
        let mut names = InputNames::default();
        let composer_lock = names.id(Cow::Borrowed(COMPOSER_LOCK));
        // Each input of every file, and each path a file a folder keeps unread names in its record, is stamped before any
        // file's inputs are built, so a file none of whose inputs changed is kept with none built.
        let mut stamped_first: BTreeMap<PathId, &[u8]> = BTreeMap::from([(composer_lock, COMPOSER_LOCK)]);
        let mut every_file_paths: Vec<InputPath> = read_by_every_file
            .iter()
            .filter_map(|file_id| self.database.get_ref(file_id).ok())
            .filter(|file| is_source(file))
            .map(|file| {
                let id = names.id(Cow::Borrowed(file.name.as_ref()));
                stamped_first.insert(id, file.name.as_ref());
                (id, [0; 16])
            })
            .chain(std::iter::once((composer_lock, [0; 16])))
            .collect();
        let first_recorded = first.recorded(&mut names, &mut stamped_first);
        let hosts_recorded = hosts.as_ref().map(|hosts| hosts.recorded(&mut names, &mut stamped_first));
        let mut stamps = stamp_each(&stamp, stamped_first.into_iter().collect())?;
        let mut every_file_inputs: Vec<&Input> = every_file_paths.iter().map(|(id, _)| &stamps[id]).collect();
        every_file_inputs.sort_unstable_by(|left, right| left.path.cmp(&right.path));
        // Whether the inputs of every file a folder's last record names are this compile's, each with its stamp, and its
        // standard library this compile's.
        let every_file_held = |last: &CompiledFiles| {
            last.library == *standard_library
                && last.every_file.len() == every_file_inputs.len()
                && last.every_file.iter().zip(&every_file_inputs).all(|(place, input)| {
                    last.paths.get(*place as usize).is_some_and(|path| path.path == input.path && path.holds(input))
                })
        };
        let first_held = every_file_held(&first.folder.last);
        let hosts_held = hosts.as_ref().is_some_and(|hosts| every_file_held(&hosts.folder.last));
        let mut first_inputs = self.inputs(
            &first,
            refused,
            &files,
            &lowerings,
            &reach,
            &dependencies,
            &modules,
            &folder_files,
            &read_by_every_file,
            &mut names,
            &first_recorded,
            &stamps,
            first_held,
        );
        let mut hosts_inputs = hosts.as_ref().zip(hosts_recorded.as_deref()).map(|(hosts, recorded)| {
            self.inputs(
                hosts,
                HashMap::default(),
                &files,
                &lowerings,
                &reach,
                &dependencies,
                &modules,
                &folder_files,
                &read_by_every_file,
                &mut names,
                recorded,
                &stamps,
                hosts_held,
            )
        });
        let (names, places) = names.ordered();
        stamps = stamps.into_iter().map(|(id, input)| (places[id as usize], input)).collect();
        let in_byte_order = |recorded: &[Option<PathId>]| -> Vec<Option<PathId>> {
            recorded.iter().map(|id| id.map(|id| places[id as usize])).collect()
        };
        let first_recorded = in_byte_order(&first_recorded);
        let hosts_recorded = hosts_recorded.as_deref().map(in_byte_order).unwrap_or_default();
        let in_place = |paths: &mut Vec<InputPath>| {
            for path in paths.iter_mut() {
                path.0 = places[path.0 as usize];
            }
            in_path_order(paths);
        };
        in_place(&mut every_file_paths);
        for inputs in std::iter::once(&mut first_inputs).chain(hosts_inputs.as_mut()) {
            inputs.input_paths.values_mut().for_each(in_place);
        }
        let mut counts: Vec<usize> =
            files.iter().filter_map(|file| Some(first_inputs.input_paths.get(&file.id)?.len())).collect();
        counts.sort_unstable();
        tracing::debug!(
            "Found the inputs of {} PHP# files: a median of {} inputs, and {} at most.",
            counts.len(),
            counts.get(counts.len() / 2).copied().unwrap_or_default(),
            counts.last().copied().unwrap_or_default(),
        );

        // Each input of an accepted file is read once, all at once, and the first in the order the files name them that
        // can't be read fails the compile, as reading them one after another did.
        let read_paths: Vec<(PathId, &[u8])> = {
            let mut seen = vec![false; names.len()];
            std::iter::once((&first, &first_inputs))
                .chain(hosts.as_ref().zip(hosts_inputs.as_ref()))
                .flat_map(|(target, inputs)| {
                    files
                        .iter()
                        .filter(|file| inputs.accepted(target, file, &lowerings))
                        .flat_map(|file| inputs.input_paths.get(&file.id).into_iter().flatten().copied())
                })
                .map(|(id, _)| id)
                .filter(|id| !stamps.contains_key(id) && !std::mem::replace(&mut seen[*id as usize], true))
                .map(|id| (id, names[id as usize].as_ref()))
                .collect()
        };
        stamps.extend(stamp_each(&stamp, read_paths)?);
        inputs.end();
        let write = Phase::start("write");
        let compiled = self.compiled(
            first,
            first_inputs,
            &files,
            &lowerings,
            &reads,
            &every_file_paths,
            &stamps,
            &first_recorded,
            standard_library,
        )?;
        let hosts = match hosts.zip(hosts_inputs) {
            Some((hosts, hosts_inputs)) => Some(self.compiled(
                hosts,
                hosts_inputs,
                &files,
                &lowerings,
                &reads,
                &every_file_paths,
                &stamps,
                &hosts_recorded,
                standard_library,
            )?),
            None => None,
        };
        write.end();

        Ok((compiled, hosts))
    }

    /// Keeps in `target` each of `files` whose key holds in its folder, as [`Self::kept`] finds it with `reads`, `forms`
    /// and `effects`. The folder's record holds no file another checker build compiled, as [`CompiledFiles::decode`]
    /// reads it.
    fn keep<Written>(
        &self,
        target: &mut Target<'_, Written>,
        files: &[&Arc<File>],
        reads: &ProjectReads,
        forms: &HashMap<Vec<u8>, u64>,
        effects: &Effects,
    ) -> Result<(), OrchestratorError> {
        let now = KeyInputs { shared: reads.shared() };
        let last = target.folder.last.key_inputs;
        let changed = |file: &File, record: &CompiledFile| {
            self.analyzed_files.contains(&file.id)
                || now.shared != last.shared
                || record.inlined.iter().any(|read| form_read(forms, read.name) != *read)
                || record.function_types.iter().any(|read| self.function_type_read(effects, read.name) != *read)
        };
        let recorded = |file: &File| match target.folder.last.refused.get(file.name.as_ref()) {
            Some(RefusedFile::Laws(record, _)) => Some(record.as_ref()),
            _ => target.folder.last.files.get(file.name.as_ref()).map(|stored| &stored.file),
        };
        let asked: Vec<&File> = files
            .iter()
            .map(|file| file.as_ref())
            .filter(|file| recorded(file).is_some_and(|record| changed(file, record)))
            .collect();
        self.read_own(reads, &asked);
        let keyed: HashSet<FileId> = asked.iter().map(|file| file.id).collect();
        target.key_inputs = now;
        for file in files {
            let Target { folder, errors, kept, kept_refusals, .. } = &mut *target;
            let computes = keyed.contains(&file.id);
            if let Some(found) = self.kept(
                file,
                &mut folder.last,
                folder.compiled,
                &mut folder.intact,
                computes,
                reads,
                forms,
                effects,
                errors,
            )? {
                kept.insert(file.id, found);
            } else if let Some(refusal) =
                self.kept_refusal(file, &mut folder.last, computes, reads, forms, effects, errors)
            {
                kept_refusals.insert(file.id, refusal);
            }
        }

        Ok(())
    }

    /// Each class-like `file` declares, by its full name, as the analysis's codebase holds its signature: whatever a
    /// file whose parse failed declared before the error, and none when it declared none.
    fn declared_classes(&self, file: &File) -> Vec<Word> {
        self.codebase.get_file_signature(&file.id).map_or_else(Vec::new, |signature| {
            signature
                .ast_nodes
                .iter()
                .filter(|node| !node.is_function && self.codebase.class_like_exists(node.name))
                .map(|node| node.name)
                .collect()
        })
    }

    /// The refusal `last` holds of `file`, taken out of it, when it holds: the analysis
    /// reports the
    /// errors that refused it, or no error refuses it, it is no standard library file, whose forms the others' lowering
    /// reads first, and its key, as [`Self::kept`] reads it, is the one `last` kept with the law issues. A law refusal
    /// holds only while no law that reaches the file is checked again, which
    /// [`IncrementalAnalysisService::compile`] checks once the files are lowered.
    #[allow(clippy::too_many_arguments)]
    fn kept_refusal(
        &self,
        file: &File,
        last: &mut CompiledFiles,
        computes: bool,
        reads: &ProjectReads,
        forms: &HashMap<Vec<u8>, u64>,
        effects: &Effects,
        errors: &HashMap<FileId, IssueCollection>,
    ) -> Option<RefusedFile> {
        let refusal = last.refused.get(file.name.as_ref())?;
        let holds = match refusal {
            RefusedFile::Errors(issues, _) => errors.get(&file.id).is_some_and(|errors| same_issues(errors, issues)),
            RefusedFile::Laws(record, _) => {
                !file.is_standard_library
                    && !errors.contains_key(&file.id)
                    && (!computes || self.current_key(file, record, reads, forms, effects) == record.key)
            }
        };

        if !holds {
            return None;
        }

        last.refused.remove(file.name.as_ref())
    }

    /// Lowers for `target` each of `files` its folder keeps no compiled file or refusal of, with `forms` to inline, as
    /// [`Self::lower_all`] lowers it, into `lowerings`. A file `lowered` lowered and neither target refuses takes that
    /// lowering instead, since a file's lowering rests only on its errors and the forms it inlines, which `lowered`
    /// passes only when they are `target`'s.
    #[allow(clippy::too_many_arguments)]
    fn lower_into<Written>(
        &self,
        target: &mut Target<'_, Written>,
        files: &[&Arc<File>],
        lowered: Option<&Target<'_, Written>>,
        forms: &InlineForms,
        reach: &Reach,
        effects: &Effects,
        session: Option<&ExternalAnalysisSession>,
        lowerings: &mut Vec<Lowering>,
    ) -> Result<(), OrchestratorError> {
        let mut stale = Vec::new();
        for file in files
            .iter()
            .filter(|file| !target.kept.contains_key(&file.id) && !target.kept_refusals.contains_key(&file.id))
        {
            let taken = lowered
                .filter(|lowered| !lowered.errors.contains_key(&file.id) && !target.errors.contains_key(&file.id))
                .and_then(|lowered| lowered.lowered.get(&file.id));
            match taken {
                Some(lowering) => {
                    target.lowered.insert(file.id, *lowering);
                }
                None => stale.push(*file),
            }
        }
        let lowered = self.lower_all(&stale, forms, &target.errors, reach, effects, session)?;
        for (file, lowered) in stale.iter().zip(lowered) {
            target.lowered.insert(file.id, lowerings.len());
            lowerings.push(match lowered {
                Ok((unit, translation)) => (Ok(unit), Some(translation)),
                Err(issues) => (Err(issues), None),
            });
        }

        Ok(())
    }

    /// What `target`'s folder reads once `refused`, the issues of each file whose law is not proved, refuse their
    /// files in it: the declarations hash of each of `files` it accepts, and the inputs of each it keeps or lowered from
    /// `lowerings` beside the inputs of every file, each path by its id in `names`. A file's inputs are each source
    /// `reach` and `dependencies` give it, the module files its check reads as `modules` places them, and the files of
    /// its folder in `folder_files` when its code reaches an extension. The files in `read_by_every_file` are inputs of
    /// every file, which the generation's inputs list names once.
    ///
    /// A file the folder keeps unread builds no inputs when `every_file_held`, the inputs of every file held, and each
    /// input its record names held: a path it reads through declarations whose file's declarations hash is the one the
    /// record holds, and every other path whose stamp in `stamps` is the one the record holds, each path by the id
    /// `recorded` gives its place in the record. Its record's inputs are then its inputs.
    #[allow(clippy::too_many_arguments)]
    fn inputs<'names, Written>(
        &'names self,
        target: &Target<'_, Written>,
        refused: HashMap<FileId, IssueCollection>,
        files: &[Arc<File>],
        lowerings: &[Lowering],
        reach: &Reach,
        dependencies: &Dependencies<'_>,
        modules: &ModuleFiles,
        folder_files: &HashMap<&'names [u8], Vec<&'names [u8]>>,
        read_by_every_file: &HashSet<FileId>,
        names: &mut InputNames<'names>,
        recorded: &[Option<PathId>],
        stamps: &HashMap<PathId, Input>,
        every_file_held: bool,
    ) -> Inputs {
        let mut inputs = Inputs { refused, read_by_declarations: HashMap::default(), input_paths: HashMap::default() };
        // Spec section 27: each file this compile writes a compiled file for whose declarations hash is not all zero is
        // read through its declarations, which its compiled file's header names.
        let stating_extern: HashSet<FileId> = self
            .codebase
            .externs
            .values()
            .flatten()
            .map(|line| line.span.file_id)
            .chain(self.codebase.extern_namespaces.iter().map(|line| line.span.file_id))
            .collect();
        let read_by_declarations: HashMap<FileId, [u8; 16]> = files
            .iter()
            .filter(|file| inputs.accepted(target, file, lowerings))
            .map(|file| (file.id, declarations_hash(&self.codebase, file, &stating_extern)))
            .filter(|(_, declarations_hash)| *declarations_hash != [0; 16])
            .collect();
        // Whether each path of the folder's last record held, by its place there: its stamp, and the hash of its
        // declarations.
        let (stamp_held, declarations_held): (Vec<bool>, Vec<bool>) = target
            .folder
            .last
            .paths
            .iter()
            .zip(recorded)
            .map(|(path, id)| match id {
                Some(id) => (
                    stamps.get(id).is_some_and(|input| path.holds(input)),
                    read_by_declarations.get(&FileId::new(&path.path)) == Some(&path.declarations_hash),
                ),
                None => (false, false),
            })
            .unzip();
        let held = |&(place, by_declarations): &(PathId, bool)| {
            let held = if by_declarations { &declarations_held } else { &stamp_held };

            held.get(place as usize).copied().unwrap_or(false)
        };
        let carried: HashSet<FileId> = target
            .kept
            .iter()
            .filter(|(_, (bytes, record))| every_file_held && bytes.is_none() && record.inputs.iter().all(held))
            .map(|(file_id, _)| *file_id)
            .collect();
        let mut input_paths: HashMap<FileId, Vec<InputPath>> = HashMap::default();
        for (file, namespace_classes, reaches_extension) in files.iter().filter_map(|file| {
            if carried.contains(&file.id) {
                return None;
            }
            if let Some((_, record)) = target.kept.get(&file.id) {
                return Some((file, &record.namespace_classes, record.reaches_extension));
            }
            let lowered = lowerings[*target.lowered.get(&file.id)?].0.as_ref().ok()?;

            Some((file, &lowered.namespace_classes, lowered.reaches_extension))
        }) {
            #[cfg(test)]
            self.inputs_built.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(file.id);
            let mut sources: HashSet<FileId> = reach.files(file.id).iter().copied().collect();
            sources.insert(file.id);
            // A file this one reaches through declarations or bodies names the hash of its declarations beside its
            // stamp, so an edit to its bodies leaves this file current: the key holds the returns and effects it read
            // from them. So does a module file, whose declarations are its `imports` line and its bindings, all a file
            // reads of it. Every other source keeps its stamp alone.
            let mut imports: Vec<InputPath> = Vec::new();
            for reached in dependencies.reached_through_bodies(file.id) {
                if sources.contains(&reached) || read_by_every_file.contains(&reached) {
                    continue;
                }
                match (read_by_declarations.get(&reached), self.database.get_ref(&reached)) {
                    (Some(declarations_hash), Ok(import)) => {
                        imports.push((names.id(Cow::Borrowed(import.name.as_ref())), *declarations_hash));
                    }
                    _ => {
                        sources.insert(reached);
                    }
                }
            }

            // Spec section 27 puts a class-like of the file's namespace in the file's folder, under its own name, so the
            // files that would declare one are inputs, stamped absent while the namespace lacks it.
            let folder = folder_of(&file.name);
            let namespace_class_files = namespace_classes.iter().filter(|_| is_source(file)).flat_map(|class| {
                let class = short_name(class);

                [".sharp", ".php"]
                    .map(|extension| Cow::Owned([folder, class.as_bytes(), extension.as_bytes()].concat()))
            });
            // Spec section 26 applies the extensions of the file's namespace with no import, so a file whose code reaches
            // an extension compiles to other code when a file of its folder gains, changes or loses one. Its inputs are
            // the folder's listing and each `.sharp` file in it. A call no extension reaches can't change this way: a
            // member the type declares wins, and a call with no member is a compile error.
            let namespace_files: Vec<Cow<'names, [u8]>> = if reaches_extension && is_source(file) {
                folder_files
                    .get(folder)
                    .into_iter()
                    .flatten()
                    .map(|name| Cow::Borrowed(*name))
                    .chain(std::iter::once(Cow::Owned([folder, SOURCE_LISTING.as_bytes()].concat())))
                    .collect()
            } else {
                Vec::new()
            };
            let mut paths: Vec<InputPath> = sources
                .into_iter()
                .filter_map(|source| self.database.get_ref(&source).ok())
                .filter(|source| source.id == file.id || is_source(source))
                .map(|source| Cow::Borrowed(source.name.as_ref()))
                .chain(namespace_class_files)
                .chain(namespace_files)
                .map(|path| (names.id(path), [0; 16]))
                .collect();
            // A module no file is at, or one this compile refuses, has no declarations hash and keeps its stamp alone.
            for path in self.module_inputs(file, dependencies, modules) {
                let declarations_hash = read_by_declarations.get(&FileId::new(&path)).copied().unwrap_or_default();
                paths.push((names.id(Cow::Owned(path)), declarations_hash));
            }
            paths.extend(imports);
            input_paths.insert(file.id, paths);
        }
        inputs.read_by_declarations = read_by_declarations;
        inputs.input_paths = input_paths;

        inputs
    }

    /// The compilation of each of `files` in `target`'s folder, with its `inputs`, in file name order, then of each plain PHP file the
    /// folder refuses, as [`Self::unlinkable_plain_php_classes`] finds them, and the [`CompiledFiles`] the next compile
    /// into the folder keeps files by. A file the folder keeps or lowered from `lowerings` compiles with what `reads`
    /// holds it read, its own inputs with the stamp `stamps` holds of each, and `standard_library`. `every_file` names
    /// the inputs every file reads, which the record keeps and the generation's inputs list names.
    /// The files compile at once, and the folder's `write` takes each accepted file's bytes as soon as they are made.
    ///
    /// A file the folder keeps carries its record into the next one. One kept with no inputs built, as [`Self::inputs`]
    /// carries it, keeps its inputs, each by the id `recorded` gives its place in the folder's last record. The next record's paths are each path a file
    /// it holds or `every_file` names, with the stamp `stamps` holds, and its library is `standard_library`.
    #[allow(clippy::too_many_arguments)]
    fn compiled<Written>(
        &self,
        mut target: Target<'_, Written>,
        inputs: Inputs,
        files: &[Arc<File>],
        lowerings: &[Lowering],
        reads: &ProjectReads,
        every_file: &[InputPath],
        stamps: &HashMap<PathId, Input>,
        recorded: &[Option<PathId>],
        standard_library: &Library,
    ) -> Result<Compiled<Written>, OrchestratorError>
    where
        Written: Send,
    {
        let Inputs { mut refused, read_by_declarations, mut input_paths } = inputs;
        let last = &target.folder.last;
        let at = |place: PathId| recorded.get(place as usize).copied().flatten();
        // The hash of the declarations a file reads through each path, from the inputs this compile built, then from the
        // record of each file it carries, whose hashes held.
        let mut declared: HashMap<PathId, [u8; 16]> = target
            .kept
            .iter()
            .filter(|(file_id, _)| !input_paths.contains_key(file_id))
            .flat_map(|(_, (_, record))| &record.inputs)
            .filter(|(_, by_declarations)| *by_declarations)
            .filter_map(|(place, _)| Some((at(*place)?, last.paths.get(*place as usize)?.declarations_hash)))
            .collect();
        declared.extend(input_paths.values().flatten().filter(|(_, hash)| *hash != [0; 16]).copied());
        let stamped = |own: &[InputPath]| -> Vec<Input> {
            own.iter().map(|&(id, declarations_hash)| Input { declarations_hash, ..stamps[&id].clone() }).collect()
        };
        // Each file the folder keeps or lowered, in file name order, with the issues that refuse it, its inputs, what it
        // keeps and the refusal it keeps.
        let made: Vec<_> = files
            .iter()
            .filter_map(|file| {
                let kept = target.kept.remove(&file.id);
                let kept_refusal = target.kept_refusals.remove(&file.id);
                (kept.is_some() || kept_refusal.is_some() || target.lowered.contains_key(&file.id))
                    .then(|| (file, refused.remove(&file.id), input_paths.remove(&file.id), kept, kept_refusal))
            })
            .collect();
        let lowered_files: Vec<&File> = made
            .iter()
            .filter(|(_, _, _, kept, kept_refusal)| kept.is_none() && kept_refusal.is_none())
            .map(|(file, ..)| file.as_ref())
            .collect();
        self.read_own(reads, &lowered_files);
        let Target { folder: Folder { compiled, write, .. }, errors, lowered, .. } = &target;
        let made: Vec<Result<Made<'_, Written>, OrchestratorError>> = made
            .into_par_iter()
            .map(|(file, issues, paths, kept, kept_refusal)| {
                if let Some(kept_refusal) = kept_refusal {
                    return Ok(match kept_refusal {
                        RefusedFile::Errors(..) => {
                            let issues = errors[&file.id].clone();
                            refused_with(file, issues.clone(), RefusedFile::Errors(issues, self.declared_classes(file)))
                        }
                        RefusedFile::Laws(record, issues) => {
                            refused_with(file, issues.clone(), RefusedFile::Laws(record, issues))
                        }
                    });
                }
                let declarations_hash = read_by_declarations.get(&file.id).copied().unwrap_or_default();
                if let Some((bytes, StoredFile { file: mut record, bytes: stored })) = kept {
                    if let Some(issues) = issues {
                        let refusal = CompiledFile { inputs: Vec::new(), ..record };
                        return Ok(refused_with(file, issues.clone(), RefusedFile::Laws(Box::new(refusal), issues)));
                    }
                    let Some(paths) = paths else {
                        let inputs = record.inputs.len();
                        record.inputs.retain_mut(|(place, _)| match at(*place) {
                            Some(id) => {
                                *place = id;
                                true
                            }
                            None => false,
                        });
                        let stored = stored.filter(|_| record.inputs.len() == inputs);

                        return Ok((
                            file,
                            Compilation::Kept,
                            Some(Record::Accepted(StoredFile { file: record, bytes: stored })),
                        ));
                    };
                    let inputs = stamped(&paths);
                    let stamps = stamps_hash(declarations_hash, &inputs);
                    let (unchanged, key) = (stamps == record.stamps, record.key);
                    let next = CompiledFile { stamps, inputs: own_inputs(&paths), ..record };
                    if unchanged {
                        return Ok((file, Compilation::Kept, Some(Record::Accepted(StoredFile::made(next)))));
                    }
                    let bytes = match bytes {
                        Some(bytes) => bytes,
                        None => compiled(file)?.filter(|bytes| !unit::is_stale(bytes, key)).ok_or_else(|| {
                            OrchestratorError::General(format!(
                                "The compiled file of {} changed while the compile ran. Compile again.",
                                String::from_utf8_lossy(&file.name)
                            ))
                        })?,
                    };
                    let Some(bytes) = unit::restamp(&bytes, declarations_hash, &inputs) else {
                        unreachable!("a compiled file the compile keeps is one `unit::is_stale` read");
                    };

                    return Ok((
                        file,
                        Compilation::Accepted(write(file, bytes)),
                        Some(Record::Accepted(StoredFile::made(next))),
                    ));
                }
                let LoweredUnit { unit, forms, namespace_classes, reaches_extension } =
                    match &lowerings[lowered[&file.id]].0 {
                        Ok(lowered) => lowered,
                        Err(issues) if errors.get(&file.id).is_none() => {
                            return Ok((file, Compilation::Refused(issues.clone()), None));
                        }
                        Err(issues) => {
                            return Ok(refused_with(
                                file,
                                issues.clone(),
                                RefusedFile::Errors(issues.clone(), self.declared_classes(file)),
                            ));
                        }
                    };
                let mut reads = reads.of(file);
                reads.inlined = unit.inlined().to_vec();
                reads.function_types = unit.function_types().to_vec();
                let key = key(file.source_hash(), &reads);
                let next = CompiledFile {
                    key,
                    inlined: reads.inlined,
                    function_types: reads.function_types,
                    forms: forms.clone(),
                    namespace_classes: namespace_classes.clone(),
                    reaches_extension: *reaches_extension,
                    classes: unit.classes().iter().map(mago_word::word).collect(),
                    exports: unit
                        .exports()
                        .iter()
                        .map(|(function, method)| (mago_word::word(function), mago_word::word(method)))
                        .collect(),
                    stamps: [0; 16],
                    inputs: Vec::new(),
                };
                if let Some(issues) = issues {
                    return Ok(refused_with(file, issues.clone(), RefusedFile::Laws(Box::new(next), issues)));
                }
                let paths = paths.unwrap_or_default();
                let inputs = stamped(&paths);
                let stamps = stamps_hash(declarations_hash, &inputs);
                let bytes = encode(unit, file.contents(), key, declarations_hash, &inputs);

                Ok((
                    file,
                    Compilation::Accepted(write(file, bytes)),
                    Some(Record::Accepted(StoredFile::made(CompiledFile {
                        stamps,
                        inputs: own_inputs(&paths),
                        ..next
                    }))),
                ))
            })
            .collect();
        let every_file_ids = every_file.iter().map(|(id, _)| *id).collect();
        let mut next = CompiledFiles {
            every_file: every_file_ids,
            library: standard_library.clone(),
            key_inputs: target.key_inputs,
            ..CompiledFiles::default()
        };
        let mut compilations = Vec::with_capacity(made.len());
        for made in made {
            let (file, compilation, record) = made?;
            match record {
                Some(Record::Accepted(record)) => {
                    next.files.insert(file.name.to_vec(), record);
                }
                Some(Record::Refused(refusal)) => {
                    next.refused.insert(file.name.to_vec(), refusal);
                }
                None => {}
            }
            compilations.push((file.id, compilation));
        }
        compilations.extend(self.unlinkable_plain_php_classes(&target.errors));
        next.place_paths(stamps, &declared, &last.paths);

        Ok((compilations, next))
    }

    /// The compiled file of `file` and what `last` kept of it, taken out of it, when its key holds: `last` keeps it, the
    /// analysis
    /// refused nothing in it, and the key of its source and the current fingerprints of the reads `last` kept, as
    /// `reads` holds the declarations, inferred returns and sets of names it reads, `forms` the fingerprint of each
    /// library form by its name and `effects` its function types' effects, is the one `last` kept and its compiled
    /// file, as `compiled` gives it, names. The compiled file is none, unread, when `intact` vouches for it.
    #[allow(clippy::too_many_arguments)]
    fn kept(
        &self,
        file: &File,
        last: &mut CompiledFiles,
        compiled: &CompiledReader<'_>,
        intact: &mut impl FnMut(&File) -> bool,
        computes: bool,
        reads: &ProjectReads,
        forms: &HashMap<Vec<u8>, u64>,
        effects: &Effects,
        errors: &HashMap<FileId, IssueCollection>,
    ) -> Result<Option<KeptFile>, OrchestratorError> {
        let Some(record) = last.files.get(file.name.as_ref()).filter(|_| !errors.contains_key(&file.id)) else {
            return Ok(None);
        };
        let key = if computes { self.current_key(file, record, reads, forms, effects) } else { record.key };
        if key != record.key {
            return Ok(None);
        }
        let bytes = if intact(file) {
            None
        } else {
            let Some(bytes) = compiled(file)?.filter(|bytes| !unit::is_stale(bytes, key)) else {
                return Ok(None);
            };
            Some(bytes)
        };

        Ok(last.files.remove(file.name.as_ref()).map(|record| (bytes, record)))
    }

    /// The key of `file`: the hash of its source and the current fingerprints of the
    /// reads `record` kept, as `reads` holds the declarations, inferred returns and sets of names it reads, `forms` the
    /// fingerprint of each library form by its name and `effects` its function types' effects.
    fn current_key(
        &self,
        file: &File,
        record: &CompiledFile,
        reads: &ProjectReads,
        forms: &HashMap<Vec<u8>, u64>,
        effects: &Effects,
    ) -> [u8; 16] {
        #[cfg(test)]
        CURRENT_KEYS.with(|keys| keys.borrow_mut().push(String::from_utf8_lossy(&file.name).into_owned()));
        let mut current = reads.of(file);
        current.inlined = record.inlined.iter().map(|read| form_read(forms, read.name)).collect();
        current.function_types =
            record.function_types.iter().map(|read| self.function_type_read(effects, read.name)).collect();

        key(file.source_hash(), &current)
    }

    /// The read of the function type `name`, fingerprinted as `effects` solve it now.
    fn function_type_read(&self, effects: &Effects, name: Word) -> Read {
        Read { name, fingerprint: function_type_fingerprint(&self.codebase, effects, name.as_bytes()) }
    }

    /// Refuses each plain PHP file that declares a class extending or implementing a PHP# type that it doesn't satisfy,
    /// spec section 22: each error the analysis reports at the class's declaration that names a PHP# declaration, as a
    /// missing `Defaults` trait or a member whose signature doesn't fit the PHP# member it implements, a case the engine
    /// refuses when it links the class. The analysis names the class in each error of its declaration's checks. A plain
    /// PHP class that takes a PHP# class's name meets that type too, and its duplicate-definition error is refused, since
    /// Composer's loader would load it in the PHP# class's place. Every other error in a plain PHP file stays the
    /// analysis's, as kotlinc checks a Java type only where it meets a Kotlin declaration and leaves every other Java
    /// error to javac: the type arguments a docblock's `@implements` or `@extends` gives a PHP# generic type among them,
    /// since the engine erases type parameters and reads no docblock.
    fn unlinkable_plain_php_classes<Written>(
        &self,
        errors: &HashMap<FileId, IssueCollection>,
    ) -> Vec<(FileId, Compilation<Written>)> {
        let in_sharp_file = |annotation: &Annotation| {
            self.database.get(&annotation.span.file_id).is_ok_and(|file| Dialect::of(&file).is_sharp())
        };
        let in_plain_php_file = |file_id: &FileId| {
            self.database
                .get(file_id)
                .is_ok_and(|file| file.file_type == FileType::Host && !Dialect::of(&file).is_sharp())
        };
        let duplicates_here = |issue: &Issue, annotation: &Annotation| {
            annotation.is_primary()
                && issue.code.as_deref() == Some(IssueCode::DuplicateDefinition.as_str())
                && in_plain_php_file(&annotation.span.file_id)
        };
        let reads_docblock = |issue: &Issue| {
            issue.code.as_deref().is_some_and(|code| {
                [
                    IssueCode::MissingTemplateParameter,
                    IssueCode::ExcessTemplateParameter,
                    IssueCode::InconsistentTemplate,
                    IssueCode::InvalidTemplateParameter,
                ]
                .iter()
                .any(|docblock| docblock.as_str() == code)
            })
        };
        let names_sharp_type =
            |name: &Word| self.codebase.get_class_like(*name).is_some_and(|class| class.flags.is_sharp());
        // A plain PHP class below a PHP# type is among the descendants of a PHP# class-like.
        let rows = self.codebase.class_like_rows();
        let below_sharp: WordSet = self
            .codebase
            .all_class_like_descendants
            .iter()
            .filter(|(parent, _)| rows.get(*parent).is_some_and(|row| row.flags.is_sharp()))
            .flat_map(|(_, descendants)| descendants.iter().copied())
            .filter(|class| rows.get(class).is_some_and(|row| in_plain_php_file(&row.file_id)))
            .collect();
        let declarations: HashSet<_> = below_sharp
            .iter()
            .filter_map(|class| self.codebase.class_likes.get(class))
            .filter(|class| class.all_parent_classes.iter().chain(&class.all_parent_interfaces).any(names_sharp_type))
            .map(|class| class.name_span.unwrap_or(class.span))
            .collect();

        let mut refused: HashMap<FileId, IssueCollection> = HashMap::default();
        for issue in errors.values().flat_map(IssueCollection::iter).filter(|issue| !reads_docblock(issue)) {
            if let Some(declaration) = issue
                .annotations
                .iter()
                .find(|annotation| declarations.contains(&annotation.span) || duplicates_here(issue, annotation))
                && issue.annotations.iter().any(in_sharp_file)
            {
                refused.entry(declaration.span.file_id).or_default().push(issue.clone());
            }
        }
        let mut refused: Vec<(FileId, IssueCollection)> = refused.into_iter().collect();
        refused.sort_unstable_by_key(|(file_id, _)| self.database.get(file_id).map(|file| file.name.clone()).ok());

        refused.into_iter().map(|(file_id, issues)| (file_id, Compilation::Refused(issues))).collect()
    }

    /// What the files' analysis read from other files: the declarations, the files whose bodies each file read, those
    /// that declare the methods whose returns it took from their bodies and those whose bodies its calls reach, which
    /// `effects` solved its functions' effects from, and what the extensions read. Each file's own reads wait for a
    /// step to ask for them, through [`Self::read_own`].
    fn reads(&self, effects: &Effects) -> ProjectReads {
        // A declaration several files hold, as two polyfill files each declare one function, is read as the one the
        // codebase keeps, else as the one in the first file by id, so every compile fingerprints the same one.
        let kept = |name: Word, is_function: bool| {
            let span = if is_function {
                self.codebase.get_function(name).map(|function| function.span)
            } else {
                self.codebase
                    .get_class_like(name)
                    .map(|class| class.span)
                    .or_else(|| self.codebase.get_constant(name).map(|constant| constant.span))
            };

            span.map(|span| span.file_id)
        };
        let rows = self.codebase.class_like_rows();
        let member_key = |class: Word, member: &mago_codex::signature::DefSignatureNode| {
            if !member.is_function || rows.get(&self.codebase.class_key(class)).is_some_and(|row| row.exact_names) {
                member.name
            } else {
                member.name.to_ascii_lowercase()
            }
        };
        let mut signatures: Vec<_> = self.codebase.file_signatures.iter().collect();
        signatures.sort_unstable_by_key(|(file_id, _)| **file_id);
        let mut declarations: HashMap<SymbolIdentifier, (FileId, u64)> = HashMap::default();
        for (file_id, signature) in signatures {
            for node in &signature.ast_nodes {
                // Which file the codebase keeps matters only for a name an earlier file declared too.
                let mut replaces: Option<bool> = None;
                let mut declare = |symbol: SymbolIdentifier, hash: u64| {
                    if !declarations.contains_key(&symbol)
                        || *replaces.get_or_insert_with(|| kept(node.name, node.is_function) == Some(*file_id))
                    {
                        declarations.insert(symbol, (*file_id, hash));
                    }
                };
                declare((node.name, empty_word()), node.signature_hash);
                for child in &node.children {
                    declare((node.name, member_key(node.name, child)), child.signature_hash);
                }
            }
        }

        let mut bodies: HashMap<FileId, HashSet<FileId>> = HashMap::default();
        // The methods whose return comes from their body are the ones the service declared returns for.
        let from_body = self.declared_returns.keys().filter(|key| {
            self.codebase
                .function_likes
                .get(*key)
                .is_some_and(|method| method.return_from_body.is_some() && method.return_type_metadata.is_some())
        });
        for method in from_body {
            let Some((_, method_file, _)) = self.declared(&declarations, *method) else {
                continue;
            };
            for origin in self.native_symbol_references.referrers_of(method) {
                if let Some(origin) = origin_file(&declarations, origin)
                    && origin != method_file
                {
                    bodies.entry(origin).or_default().insert(method_file);
                }
            }
        }
        for (file_id, callee_files) in effects.callee_files(&self.codebase) {
            bodies.entry(file_id).or_default().extend(callee_files);
        }

        // Each PHP# file read what every file's hooks, issue filters and providers read, as `extension_reads` says, but
        // a declaration of its own, which `ProjectReads::of` leaves out of the one list every file shares.
        let extension_reads = super::extension_reads(&self.file_states, &self.pass_reads);
        let mut shared_signatures: Vec<(Read, FileId)> = extension_reads
            .symbols
            .keys()
            .flat_map(|read| self.with_ancestors(read.symbol.0))
            .filter_map(|symbol| self.declared(&declarations, (symbol, empty_word())))
            .map(|(target, target_file, hash)| (Read { name: target.0, fingerprint: hash }, target_file))
            .collect();
        let mut shared_listed: Vec<Read> = extension_reads.listings.iter().map(answered).collect();
        shared_signatures.sort();
        shared_signatures.dedup();
        shared_listed.sort();
        shared_listed.dedup();

        ProjectReads { declarations, bodies, own: Mutex::default(), shared_signatures, shared_listed }
    }

    /// Builds into `reads` the own reads of each of `files` it holds none of yet, each list in order: each declaration
    /// the file read through its signature, each method whose return it took from its body, and each set of names its
    /// own analysis listed.
    fn read_own(&self, reads: &ProjectReads, files: &[&File]) {
        let mut own = reads.own.lock().unwrap_or_else(PoisonError::into_inner);
        let mut built: HashMap<FileId, Reads> =
            files.iter().filter(|file| !own.contains_key(&file.id)).map(|file| (file.id, Reads::default())).collect();
        if built.is_empty() {
            return;
        }
        let names: WordSet =
            files.iter().filter(|file| built.contains_key(&file.id)).map(|file| word(&file.name)).collect();
        let symbols: WordSet = built
            .keys()
            .filter_map(|file_id| self.codebase.file_signatures.get(file_id))
            .flat_map(|signature| signature.ast_nodes.iter().map(|node| node.name))
            .collect();
        self.native_symbol_references.for_each_reference_from(&names, &symbols, |origin, target, _| {
            let Some(origin) = origin_file(&reads.declarations, origin) else {
                return;
            };
            let Some(file_reads) = built.get_mut(&origin) else {
                return;
            };
            let Some((target, target_file, hash)) = self.declared(&reads.declarations, target) else {
                return;
            };
            if origin == target_file {
                return;
            }

            let name = if target.1.is_empty() {
                target.0
            } else {
                word([target.0.as_bytes(), b"::", target.1.as_bytes()].concat())
            };
            if let Some(method) = self.codebase.function_likes.get(&target)
                && method.return_from_body.is_some()
                && let Some(returned) = &method.return_type_metadata
            {
                file_reads.bodies.push(Read { name, fingerprint: xxh3_64(returned.type_union.get_id().as_bytes()) });
            }
            file_reads.signatures.push(Read { name, fingerprint: hash });
        });
        // A file's own analysis reads a set whole for itself alone.
        for (file_id, file_reads) in &mut built {
            if let Some(state) = self.file_states.get(file_id) {
                file_reads.listed.extend(state.reads.listings.iter().map(answered));
            }
            file_reads.signatures.sort();
            file_reads.bodies.sort();
            file_reads.listed.sort();
        }
        own.extend(built);
    }

    /// The declaration `target` reads, by `declarations`: its own, else for a member the one its class, a trait it
    /// uses, a parent or an interface declares, with that declaration's file and signature hash.
    fn declared(
        &self,
        declarations: &HashMap<SymbolIdentifier, (FileId, u64)>,
        target: SymbolIdentifier,
    ) -> Option<(SymbolIdentifier, FileId, u64)> {
        let find = |class: Word| {
            [(class, target.1), (self.codebase.class_key(class), target.1)]
                .into_iter()
                .find_map(|member| declarations.get(&member).map(|(file_id, hash)| (member, *file_id, *hash)))
        };
        if target.1.is_empty() {
            return find(target.0);
        }

        let mut class = Some(target.0);
        while let Some(name) = class {
            let metadata = self.codebase.get_class_like(name)?;
            if let Some(found) = find(name).or_else(|| metadata.used_traits.iter().find_map(|t| find(*t))) {
                return Some(found);
            }
            class = metadata.direct_parent_class;
        }

        let metadata = self.codebase.class_likes.get(&target.0)?;
        metadata.all_parent_interfaces.iter().find_map(|interface| find(*interface))
    }

    /// Spec section 32: the module files the check of `file` reads, whether a file is at each or not, as `modules`
    /// places them. The `imports` line of the module of the file's namespace or of a namespace above it limits what the
    /// file imports. A module's bindings, a listener's constructor and a program's constructor also take each service
    /// from the module of the taking class's namespace or of a namespace above it, so a file that declares a module, a
    /// listener or a program also reads the modules of each namespace a module of it serves, and of each class its
    /// check read. An environment module also reads its environment's modules. An addition or a deletion of one makes
    /// the compiled file stale, and so does an edit that changes its `imports` line or a binding: the compiled file
    /// names the hash of each one's declarations, so an edit that leaves them as they were leaves it current.
    fn module_inputs(&self, file: &File, dependencies: &Dependencies<'_>, modules: &ModuleFiles) -> Vec<Vec<u8>> {
        if !is_source(file) {
            return Vec::new();
        }

        let mut namespaces: Vec<Vec<u8>> =
            modules.namespaces.get(&file.id).map(|namespace| namespace.to_ascii_lowercase()).into_iter().collect();
        let declared: Vec<&ModuleMetadata> =
            self.codebase.modules.iter().filter(|module| module.file.as_bytes() == file.name.as_ref()).collect();
        let mut environments = Vec::new();
        if !declared.is_empty() || modules.built.contains(&file.id) {
            let read = dependencies.top_level_references(word(file.name.as_ref())).iter();
            let read = read.filter_map(|(class, _)| self.codebase.get_class_like(*class));
            namespaces.extend(read.map(|class| namespace_of(class.name.as_bytes()).to_ascii_lowercase()));
            namespaces.extend(declared.iter().map(|module| module.namespace.as_bytes().to_vec()));
            environments.extend(declared.iter().filter_map(|module| match module.kind {
                ModuleKind::Environment(environment) => Some(environment),
                ModuleKind::Base | ModuleKind::Test => None,
            }));
        }
        namespaces.sort_unstable();
        namespaces.dedup();

        namespaces.iter().flat_map(|namespace| modules.paths(namespace, &environments)).collect()
    }

    /// Where the modules of each namespace are, for [`Self::module_inputs`], once this analysis's modules are recorded.
    fn module_files(&self) -> ModuleFiles {
        let mut namespaces: HashMap<FileId, Vec<u8>> = HashMap::default();
        // A machine's case classes are named under the machine, so a file's own namespace is the shortest of the
        // class-likes its state keeps.
        let rows = self.codebase.class_like_rows();
        for (file_id, state) in &self.file_states {
            let shortest = state
                .entry_keys
                .class_like_names
                .iter()
                .filter_map(|name| rows.get(name))
                .map(|row| namespace_of(row.original_name.as_bytes()))
                .min_by_key(|namespace| namespace.len());
            if let Some(namespace) = shortest {
                namespaces.insert(*file_id, namespace.to_vec());
            }
        }
        for import in &self.codebase.namespace_imports {
            namespaces.entry(import.span.file_id).or_insert_with(|| import.namespace.as_bytes().to_vec());
        }

        let mut folders: HashMap<Vec<u8>, BTreeSet<Vec<u8>>> = HashMap::default();
        namespaces.retain(|file_id, namespace| {
            let Some(file) = self.database.get(file_id).ok().filter(|file| is_source(file)) else {
                return false;
            };
            if namespace.is_empty() {
                return false;
            }

            // PSR-4 maps each folder below a namespace's folder to the namespace of the same name below it, so a
            // folder whose last part names its namespace's last part is held in the folder of the namespace above.
            let (mut folder, mut namespace) = (folder_of(&file.name), namespace.as_slice());
            loop {
                folders.entry(namespace.to_ascii_lowercase()).or_default().insert(folder.to_vec());
                let Some(separator) = namespace.iter().rposition(|byte| *byte == b'\\') else {
                    break;
                };
                let Some(inner) = folder.strip_suffix(b"/") else {
                    break;
                };
                let start = inner.iter().rposition(|byte| *byte == b'/').map_or(0, |slash| slash + 1);
                if inner[start..] != namespace[separator + 1..] {
                    break;
                }
                (folder, namespace) = (&folder[..start], &namespace[..separator]);
            }

            true
        });
        let programs = rows.values().filter(|row| row.declares_program_entry()).map(|row| row.file_id);
        let built =
            self.codebase.listener_rows().values().map(|listener| listener.span.file_id).chain(programs).collect();

        ModuleFiles { recorded: self.modules(), folders, namespaces, built }
    }

    /// `name` and, when it names a class-like, every class, interface and trait it inherits from, since an extension
    /// that read a class-like read its inherited members too.
    fn with_ancestors(&self, name: Word) -> Vec<Word> {
        let Some(class_like) = self.codebase.get_class_like(name) else {
            return vec![name];
        };

        let classes = std::iter::once(class_like.name).chain(class_like.all_parent_classes.iter().copied());
        let traits = classes
            .clone()
            .filter_map(|class| self.codebase.get_class_like(class))
            .flat_map(|class| class.used_traits.iter().copied());

        classes.chain(class_like.all_parent_interfaces.iter().copied()).chain(traits).collect()
    }

    /// The effects solve over every file's bodies, as the analysis ran it, which a PHP# function's type lists, spec
    /// section 29. The first ask after the analysis the service holds changed its name reads the solve the service's
    /// store holds for that name, or else solves it, reading each file's summaries the store holds the first time, and
    /// every later ask reads that solve.
    #[must_use]
    pub fn effects(&self) -> &Effects {
        match self.effects.get() {
            Some((_, effects)) => effects,
            None => self.effects_over(self.declarations_name()),
        }
    }

    /// [`Self::effects`], whose first ask names the solve from `declarations`, the name of the declarations the
    /// service holds.
    pub(super) fn effects_over(&self, declarations: ObjectId) -> &Effects {
        &self
            .effects
            .get_or_init(|| {
                let name = self.effects_name(declarations);
                let store = self.queries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(effects) = store.as_ref().and_then(|store| store.answer(store.effects, name)) {
                    return (name, effects);
                }
                let objects = store.as_ref().map(|store| &store.objects);
                let mut states: Vec<_> = self.file_states.iter().collect();
                states.sort_unstable_by_key(|(file_id, _)| **file_id);
                let unread = states.iter().filter(|(_, state)| state.effect_summaries.held.get().is_none()).count();
                tracing::debug!(
                    "Solving the effects of {} files, reading the summaries of {unread} from the store.",
                    states.len()
                );
                #[cfg(test)]
                self.summaries_read.fetch_add(unread, std::sync::atomic::Ordering::Relaxed);
                let read: Vec<&Arc<[EffectSummary]>> =
                    states.par_iter().map(|(_, state)| state.effect_summaries.read(objects)).collect();
                let library = self.library.iter().flat_map(|library| library.effect_summaries.iter());
                let summaries: Vec<&EffectSummary> =
                    library.chain(read.into_iter().flat_map(|summaries| summaries.iter())).collect();
                #[cfg(test)]
                self.solves.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                (name, Effects::solve(&self.codebase, &summaries))
            })
            .1
    }

    /// The standard library's inline forms, as [`Self::compile`] lowers every other PHP# file with them, which `mago
    /// convert` reads to find the library member that runs a PHP function. The library's files are those `compile`
    /// lowers first, and `refusing` keeps the errors that refuse one, as it does for `compile`, so no form comes from a
    /// file `compile` refuses.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, or when re-analyzing a library file fails.
    pub fn standard_library_forms(
        &mut self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<InlineForms, OrchestratorError> {
        let lowered = self.lowered_library_forms(refusing)?;

        Ok(self.and_codex_forms(lowered).into_iter().collect())
    }

    /// The standard library's codex, which `mago compile` writes when it compiles the library's own package.
    ///
    /// It holds the scan of the library's files, each method's return as the analysis of its body gave it, what each of
    /// the library's bodies does by itself, and the inline forms of the library files `compile` lowers and doesn't
    /// refuse, by `refusing` as `compile` takes it, in name order.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, or when re-analyzing a library file fails.
    pub fn library_codex(
        &mut self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<LibraryCodex, OrchestratorError> {
        let mut forms = self.lowered_library_forms(refusing)?;
        forms.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        let mut metadata = self.library_scan()?;
        for (key, method) in &mut metadata.function_likes {
            if method.return_from_body.is_some()
                && let Some(analyzed) = self.codebase.function_likes.get(key)
            {
                method.return_type_metadata.clone_from(&analyzed.return_type_metadata);
            }
        }
        let effect_summaries = {
            let store = self.queries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let objects = store.as_ref().map(|store| &store.objects);
            let mut library: Vec<(&FileId, &Arc<[EffectSummary]>)> = self
                .file_states
                .iter()
                .filter(|(file_id, _)| self.database.get_ref(file_id).is_ok_and(|file| file.is_standard_library))
                .map(|(file_id, state)| (file_id, state.effect_summaries.read(objects)))
                .collect();
            library.sort_unstable_by_key(|(file_id, _)| **file_id);

            library.into_iter().flat_map(|(_, summaries)| summaries.iter().cloned()).collect()
        };

        let translations = self.library_translations()?.into_iter().map(Arc::new).collect();

        Ok(LibraryCodex::new(metadata, effect_summaries, forms, translations))
    }

    /// The Lean translation of each standard library file, in name order, with every declaration a project's law may
    /// reach: each of the library's class-likes and each of their methods and properties, and all they reach.
    fn library_translations(&self) -> Result<Vec<Translation>, OrchestratorError> {
        let files = self.sharp_files();
        let library: Vec<&Arc<File>> = files.iter().filter(|file| file.is_standard_library).collect();
        let ids: HashSet<FileId> = library.iter().map(|file| file.id).collect();
        let reach =
            Reach::reaching_files(&self.codebase, &self.native_symbol_references, |file_id| ids.contains(&file_id));
        let (errors, _) = self.errors(|issues| issues);
        let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let translations = self.checked_all(
            &library,
            &InlineForms::default(),
            &errors,
            self.effects(),
            session.as_ref(),
            |checked, _, _| translate(checked, &reach, &self.codebase),
        )?;

        Ok(translations.into_iter().filter_map(Result::ok).collect())
    }

    /// The translations of the standard library's codex, which a project's laws take the library's declarations from,
    /// decoded when a law check first asks for them.
    fn codex_translations(&self) -> Result<Vec<Arc<Translation>>, OrchestratorError> {
        let Some(library) = &self.library else {
            return Ok(Vec::new());
        };

        library.translations().map(<[Arc<Translation>]>::to_vec).map_err(|_| {
            OrchestratorError::General(
                "The PHP# standard library's codex is damaged: its law translations don't decode. Reinstall the PHP# \
                 standard library."
                    .to_owned(),
            )
        })
    }

    /// `forms`, with the inline forms of the standard library's codex after them.
    fn and_codex_forms(&self, mut forms: Vec<(Vec<u8>, InlineForm)>) -> Vec<(Vec<u8>, InlineForm)> {
        forms.extend(self.library.iter().flat_map(|library| library.forms.iter().cloned()));
        forms
    }

    /// The inline forms of the standard library files [`Self::compile`] lowers and doesn't refuse, by `refusing`.
    fn lowered_library_forms(
        &self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<Vec<(Vec<u8>, InlineForm)>, OrchestratorError> {
        if !self.initialized {
            return Err(OrchestratorError::General(
                "analyze() must be called before standard_library_forms()".to_string(),
            ));
        }

        let files = self.sharp_files();
        let library: Vec<&Arc<File>> = files.iter().filter(|file| file.is_standard_library).collect();
        let (errors, _) = self.errors(refusing);
        let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let reach = Reach::new(&self.codebase, &self.native_symbol_references);
        let lowered =
            self.lower_all(&library, &InlineForms::default(), &errors, &reach, self.effects(), session.as_ref())?;
        // A library file whose lowering panicked gives no forms, so a defect of the compiler never leaves a caller
        // without them unseen: it fails the call with the internal compiler error.
        let panics: Vec<&str> = lowered
            .iter()
            .filter_map(|lowered| lowered.as_ref().err())
            .flat_map(|issues| issues.iter())
            .filter(|issue| issue.code.as_deref() == Some(INTERNAL_COMPILER_ERROR))
            .map(|issue| issue.message.as_str())
            .collect();
        if !panics.is_empty() {
            return Err(OrchestratorError::General(panics.join("\n")));
        }

        Ok(lowered.into_iter().filter_map(Result::ok).flat_map(|(lowered, _)| lowered.forms).collect())
    }

    /// The issues that refuse the laws of the last analysis before any proof, as [`Self::compile`]'s `check` reports them.
    ///
    /// They are the [`refusals`] of the laws of the workspace's own files, each in the file that states its law, and no
    /// Lean process starts. A law file's last check holds until it or a file its laws reach is analyzed again, so only
    /// the law files with no check that holds are checked: each PHP# file their laws reach is translated, a package's
    /// too, as `compile` translates it, but a file with an error the analysis reported, as `compile` leaves a file its
    /// errors refuse, so a law that reaches one is refused for it. A scan analyzes no method body, so it refuses no law.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, or when re-analyzing a file fails.
    pub fn law_refusals(&mut self) -> Result<HashMap<FileId, IssueCollection>, OrchestratorError> {
        if !self.initialized {
            return Err(OrchestratorError::General("analyze() must be called before law_refusals()".to_string()));
        }
        if self.scan_only {
            return Ok(HashMap::default());
        }

        let laws = Phase::start("laws");
        let reach = self.reach(self.declarations_name());
        let (law_files, _) = self.law_reach(&reach);
        self.checked_laws.retain(|law_file, _| law_files.contains(law_file));
        let unchecked: Vec<FileId> =
            law_files.into_iter().filter(|law_file| !self.checked_laws.contains_key(law_file)).collect();
        if !unchecked.is_empty() {
            let reached: HashSet<FileId> =
                unchecked.iter().flat_map(|law_file| reach.files(*law_file)).copied().collect();
            // A standard library file the project installs is translated in the library's codex, so none is checked
            // here.
            let files: Vec<Arc<File>> = self
                .database
                .files()
                .filter(|file| reached.contains(&file.id) && Dialect::of(file).is_sharp())
                .filter(|file| !(file.is_standard_library && file.file_type == FileType::Builtin))
                .collect();
            let reached_files: Vec<&Arc<File>> = files.iter().collect();
            let (errors, _) = self.errors(|issues| issues);
            let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
            let translations = self.checked_all(
                &reached_files,
                &InlineForms::default(),
                &errors,
                self.effects(),
                session.as_ref(),
                |checked, _, _| translate(checked, &reach, &self.codebase),
            )?;
            let errored: HashSet<FileId> = errors.keys().copied().collect();
            let translations: Vec<Arc<Translation>> = translations
                .into_iter()
                .filter_map(Result::ok)
                .map(Arc::new)
                .chain(self.codex_translations()?)
                .collect();
            let mut refused = refusals(&translations, &errored);
            for law_file in unchecked {
                let refusals = refused.remove(&law_file).unwrap_or_default();
                self.checked_laws.insert(law_file, CheckedLaw::new(refusals, &reach, law_file));
            }
        }
        laws.end();

        Ok(self
            .checked_laws
            .iter()
            .filter(|(_, checked)| !checked.refusals.is_empty())
            .map(|(law_file, checked)| (*law_file, checked.refusals.clone()))
            .collect())
    }

    /// Forgets each law file's check that the last pass made stale: one whose law file, or a file its laws reached, it
    /// analyzed again.
    pub(super) fn forget_checked_laws(&mut self) {
        let analyzed = &self.analyzed_files;
        self.checked_laws
            .retain(|law_file, checked| !analyzed.contains(law_file) && checked.reached.is_disjoint(analyzed));
    }

    /// The workspace's own files that state a law, whose laws [`Self::law_refusals`] refuses, and each file those laws
    /// reach, by `reach`.
    fn law_reach(&self, reach: &Reach) -> (HashSet<FileId>, HashSet<FileId>) {
        let law_files: HashSet<FileId> = reach
            .law_files()
            .filter(|law_file| self.database.get_ref(law_file).is_ok_and(|file| file.file_type == FileType::Host))
            .collect();
        let reached = law_files.iter().flat_map(|law_file| reach.files(*law_file)).copied().collect();

        (law_files, reached)
    }

    /// The PHP# files [`Self::compile`] lowers, the workspace's own, in file name order.
    fn sharp_files(&self) -> Vec<Arc<File>> {
        let mut files: Vec<Arc<File>> = self
            .database
            .files()
            .filter(|file| file.file_type == FileType::Host && Dialect::of(file).is_sharp())
            .collect();
        files.sort_unstable_by(|a, b| a.name.cmp(&b.name));

        files
    }

    /// The last analysis's errors, a package's PHP# file's that it reports none of among them, by file: those that
    /// refuse their file, as `refusing` keeps them, and those of each other file, which refuse nothing. A file's errors
    /// that say it doesn't lower refuse it whatever `refusing` keeps, as in the hosts' compile, whose type errors refuse
    /// no file, spec section 27.
    fn errors(
        &self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> (HashMap<FileId, IssueCollection>, HashMap<FileId, IssueCollection>) {
        let by_file = |issues: IssueCollection| {
            let mut by_file: HashMap<FileId, IssueCollection> = HashMap::default();
            for issue in issues {
                if let Some(span) = issue.primary_span() {
                    by_file.entry(span.file_id).or_default().push(issue);
                }
            }

            by_file
        };
        let reported: IssueCollection = self
            .collect_all_issues()
            .into_iter()
            .chain(self.file_states.values().flat_map(|state| state.package_errors.iter().cloned()))
            .filter(|issue| issue.level == Level::Error)
            .collect();
        let mut errors = by_file(refusing(reported.clone()));
        let mut unrefused = by_file(reported);
        for (file_id, refusals) in lowering_refusals(&unrefused) {
            errors.entry(file_id).or_insert(refusals);
        }
        unrefused.retain(|file_id, _| !errors.contains_key(file_id));

        (errors, unrefused)
    }

    /// Lowers each of `files` with `forms` to inline, gives a standard library file's own inline forms, and translates
    /// it to Lean as far as `reach` asks, as [`Self::checked_all`] checks it.
    fn lower_all(
        &self,
        files: &[&Arc<File>],
        forms: &InlineForms,
        errors: &HashMap<FileId, IssueCollection>,
        reach: &Reach,
        effects: &Effects,
        session: Option<&ExternalAnalysisSession>,
    ) -> Result<Vec<Lowered>, OrchestratorError> {
        self.checked_all(files, forms, errors, effects, session, |checked, namespace_classes, reaches_extension| {
            let forms = if checked.file().is_standard_library { inline_forms(checked) } else { Vec::new() };

            (
                LoweredUnit { unit: lower(checked), forms, namespace_classes, reaches_extension },
                translate(checked, reach, &self.codebase),
            )
        })
    }

    /// Gives what `output` makes of the checked program of each of `files`, with `forms` to inline, the class-likes of
    /// its namespace that would win over a default class-like it names and whether its code reaches a PHP# extension
    /// member, the files with errors that refuse them refused. Each file is checked from what the last analysis gave
    /// its lowering, or, where that analysis kept none, as an incremental one keeps none, from an analysis of the file
    /// alone. A file with a parse error or an error that refuses it is refused without being analyzed again, since its
    /// refusal holds only those errors. A file whose errors refuse nothing, as each in the hosts' folder, lowers as
    /// written, as `tsc` emits despite type errors, spec section 27. A panic of `output` is a defect of the compiler,
    /// which refuses the file with an [`INTERNAL_COMPILER_ERROR`] naming it, as rustc reports a panic and
    /// rust-analyzer turns one into a failed request.
    fn checked_all<T>(
        &self,
        files: &[&Arc<File>],
        forms: &InlineForms,
        errors: &HashMap<FileId, IssueCollection>,
        effects: &Effects,
        session: Option<&ExternalAnalysisSession>,
        output: impl Fn(&CheckedProgram<'_>, Vec<Word>, bool) -> T + Sync,
    ) -> Result<Vec<Result<T, IssueCollection>>, OrchestratorError>
    where
        T: Send,
    {
        files
            .par_iter()
            .map(|file| {
                let issues: Vec<Issue> =
                    errors.get(&file.id).map(|issues| issues.iter().cloned().collect()).unwrap_or_default();
                let arena = LocalArena::new();
                let program = parse_file_with_settings(&arena, file, self.parser_settings);
                let names = NameResolver::new(&arena).resolve_in(
                    program,
                    &self.namespace_classes,
                    &self.changing_members,
                    &self.extern_namespaces,
                );
                let mut namespace_classes: Vec<Word> = names.namespace_classes().map(mago_word::word).collect();
                namespace_classes.sort();
                let kept = self
                    .file_states
                    .get(&file.id)
                    .and_then(|state| Some((state.lowering_input.as_ref()?, state.reaches_extension)));
                let analyzed;
                let (input, reaches_extension) = match kept {
                    Some(kept) => kept,
                    None if issues.is_empty() && program.errors.is_empty() => {
                        #[cfg(test)]
                        self.analyzed_to_lower
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .insert(file.id);
                        // This analysis of the one file records exactly what its code reaches, unlike the references
                        // the warm path keeps from a method it analyzed before.
                        let mut result = AnalysisResult::new(SymbolReferences::new());
                        let artifacts = self
                            .file_analyzer(&arena, file, &names, session)
                            .analyze_with_artifacts(program, &mut result)?;
                        analyzed = (
                            artifacts.into_lowering_input(),
                            super::reaches_extension(&self.codebase, &result.symbol_references),
                        );
                        (&analyzed.0, analyzed.1)
                    }
                    None => {
                        analyzed = (LoweringInput::default(), false);
                        (&analyzed.0, analyzed.1)
                    }
                };

                Ok(match check(file, program, names, input, &self.codebase, effects, forms, &issues) {
                    Ok(checked) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        output(&checked, namespace_classes, reaches_extension)
                    }))
                    .map_err(|panic| IssueCollection::from(vec![internal_compiler_error(file, panic.as_ref())])),
                    Err(Refusal::Parse(errors)) => Err(errors.iter().map(Issue::from).collect()),
                    Err(Refusal::Compile(errors)) => Err(IssueCollection::from(errors)),
                })
            })
            .collect()
    }
}

/// The errors among `errors` that say a file doesn't lower, by file, spec section 27: no lowering writes such a file
/// as written.
fn lowering_refusals(errors: &HashMap<FileId, IssueCollection>) -> HashMap<FileId, IssueCollection> {
    errors
        .iter()
        .filter_map(|(file_id, issues)| {
            let refusals: Vec<Issue> = issues.iter().filter(|issue| refuses_lowering(issue)).cloned().collect();

            (!refusals.is_empty()).then(|| (*file_id, IssueCollection::from(refusals)))
        })
        .collect()
}

/// Whether `issue`, by its code, says its file doesn't lower: an error of the parser or of the semantic checks, which
/// says the code isn't PHP#, as `[1, , 2]` and a write to `PHP_INT_MAX` are, or an `unevaluated-code` error, after
/// which the analysis reads no further statement of the block, so it types none of their expressions and PHP#
/// compiles none, spec section 7.
fn refuses_lowering(issue: &Issue) -> bool {
    matches!(issue.code.as_deref(), Some(PARSE_ERROR_CODE | SYNTAX_ERROR_CODE | SEMANTICS_ISSUE_CODE))
        || issue.code.as_deref() == Some(IssueCode::UnevaluatedCode.as_str())
}

/// The code of the error a panic in the lowering of a file gives, a defect of the compiler.
pub const INTERNAL_COMPILER_ERROR: &str = "internal-compiler-error";

/// The internal compiler error of `file`, whose lowering panicked with `panic`: a defect of the compiler, never of the
/// file, which the error names with the panic's text, as rustc names a panic.
fn internal_compiler_error(file: &File, panic: &(dyn std::any::Any + Send)) -> Issue {
    let text = panic
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no text".to_owned());
    let name = String::from_utf8_lossy(&file.name);

    Issue::error(format!("Internal compiler error: the lowering of {name} panicked: {text}"))
        .with_code(INTERNAL_COMPILER_ERROR)
        .with_help("This is a defect of the PHP# compiler, not of the file. Report it with the file.")
}

/// The name `listing` enters a key under: what it lists, and the class-like or namespace it lists for or the method
/// search it lists by.
fn listing_name(listing: &Listing) -> Vec<u8> {
    match listing {
        Listing::ClassLikes(kind) => format!("class-likes of kind {kind}").into_bytes(),
        Listing::Functions => b"functions".to_vec(),
        Listing::Constants => b"constants".to_vec(),
        Listing::DirectDescendants(class) => [b"direct descendants of ", class.as_bytes()].concat(),
        Listing::Descendants(class) => [b"descendants of ", class.as_bytes()].concat(),
        Listing::Namespace(namespace) => [b"namespace ", namespace.as_bytes()].concat(),
        Listing::Methods(search) => [b"methods ", search.as_bytes()].concat(),
        Listing::InitialValues => b"initial values".to_vec(),
        Listing::InteropNamesakes(mark, name) => [b"namesakes of ", mark.as_bytes(), b" ", name.as_bytes()].concat(),
    }
}

/// Returns `true` for a file whose edit can make a `.sharpc` file stale: every loaded file outside `vendor/`, which
/// `composer.lock` stands for, other than the prelude's.
fn is_source(file: &File) -> bool {
    file.file_type != FileType::Builtin && !file.name.starts_with(VENDOR)
}

/// The hash of the declarations of the PHP# file `file`, spec section 27, from its signature in `codebase`.
///
/// It is the hash [`unit::declarations_hash`] gives, which the file's compiled file's header names, and each file that
/// reads its declarations or bodies names for it beside its stamp. It is all zero, so every file that reads
/// it keeps its stamp, for a file in `vendor/`, which `composer.lock` stands for, a file outside the workspace, a file
/// in `stating_extern`, the files that state an `extern` line, and a file whose signature holds no declaration, as one
/// of an event or a struct: no signature holds an `extern` line, an event or a struct.
fn declarations_hash(codebase: &CodebaseMetadata, file: &File, stating_extern: &HashSet<FileId>) -> [u8; 16] {
    if !Dialect::of(file).is_sharp()
        || !is_source(file)
        || Path::new(String::from_utf8_lossy(&file.name).as_ref()).is_absolute()
        || stating_extern.contains(&file.id)
    {
        return [0; 16];
    }

    codebase
        .get_file_signature(&file.id)
        .filter(|signature| !signature.ast_nodes.is_empty())
        .map_or([0; 16], unit::declarations_hash)
}

/// The workspace-relative folder of the file `name`, with its trailing `/`, or nothing for a file at the root.
fn folder_of(name: &[u8]) -> &[u8] {
    &name[..name.iter().rposition(|byte| *byte == b'/').map_or(0, |slash| slash + 1)]
}

/// The namespace of the class-like named `name`, as PHP writes both, or nothing for one of the root namespace.
fn namespace_of(name: &[u8]) -> &[u8] {
    &name[..name.iter().rposition(|byte| *byte == b'\\').unwrap_or(0)]
}

/// Spec section 32: where the modules of each namespace are, as a compiled file names them as inputs.
///
/// The engine reads a class's modules from the listener table's record of each module by the namespace it serves,
/// so a file names the file of each recorded module it reads. A module added for a namespace sits in a folder that
/// holds a file of the namespace, or in a PSR-4 parent of one, so a file also names the `Module.sharp` of each such
/// folder, stamped absent while no file is there. A file added beside a module, other than a module, changes no input.
struct ModuleFiles {
    /// Each base and environment module the listener table records.
    recorded: Vec<RecordedModule>,
    /// Each folder, with its trailing `/`, that holds a source file of a namespace or is a PSR-4 parent of a folder
    /// that holds one of a namespace below it, by the namespace in lowercase, as PHP writes it.
    folders: HashMap<Vec<u8>, BTreeSet<Vec<u8>>>,
    /// The namespace each source file declares, as PHP writes it, for each such file of a namespace other than the
    /// root one.
    namespaces: HashMap<FileId, Vec<u8>>,
    /// Each file that declares a listener or a program, whose class PHP# builds through the container, spec sections
    /// 15 and 27.
    built: HashSet<FileId>,
}

impl ModuleFiles {
    /// The files of the modules that serve `namespace`, in lowercase as PHP writes it, and each namespace above it but
    /// the root one: each recorded base module of them, and each of `environments`', and the `Module.sharp` and
    /// `Module.<Environment>.sharp` of each of their folders.
    fn paths(&self, namespace: &[u8], environments: &[Word]) -> Vec<Vec<u8>> {
        let names: Vec<Vec<u8>> = std::iter::once(MODULE_FILE.as_bytes().to_vec())
            .chain(environments.iter().map(|environment| [b"Module.", environment.as_bytes(), b".sharp"].concat()))
            .collect();
        let mut paths = Vec::new();
        let mut served = namespace;
        while !served.is_empty() {
            paths.extend(
                self.recorded
                    .iter()
                    .filter(|module| module.namespace.as_bytes() == served)
                    .filter(|module| module.environment.as_ref().is_none_or(|named| environments.contains(named)))
                    .map(|module| module.file.as_bytes().to_vec()),
            );
            for folder in self.folders.get(served).into_iter().flatten() {
                paths.extend(names.iter().map(|name| [folder.as_slice(), name.as_slice()].concat()));
            }
            served = namespace_of(served);
        }

        paths
    }
}

/// The cascade's edges, indexed to walk backward from a file to the source files whose signature edit makes the warm
/// path re-analyze it.
///
/// With every declaration of a source file `E` changed, the warm path re-analyzes a file `F` when the cascade from
/// `E`'s declarations reaches `F`: its top-level code, one of its declarations, or a member of one.
/// [`SymbolReferences::get_invalid_symbols`] walks that forward from `E`. This walks the same
/// [`SymbolReferences::cascade_edges`] backward from `F`, to every declaration whose change reaches it, and answers
/// the files that declare them.
///
/// It skips the [`CascadeEdge::Inherits`] edges. The compile step runs after a full analysis, which records a
/// signature reference from every class to each parent, interface and trait it has, so a parent's change reaches the
/// class through that reference. The warm cascade follows `Inherits` edges for the warm graph, which can lose the
/// reference while a parent is deleted and re-added.
///
/// It works out the set of each file of the analysis once, and the plugins' set, which [`ReachedFiles`] holds: the
/// declarations that reach each other form one strongly connected part, and each part's source files are its own
/// declarations' and those of every part it reaches, which come before it.
struct CascadeWalk<'service> {
    service: &'service IncrementalAnalysisService,
    /// The declarations each declaration's signature references.
    signature: HashMap<SymbolIdentifier, Vec<SymbolIdentifier>>,
    /// The declarations each declaration's signature or body references.
    references: HashMap<SymbolIdentifier, Vec<SymbolIdentifier>>,
    /// The declarations each file's top-level code references, by file name.
    files: HashMap<Word, Vec<SymbolIdentifier>>,
    /// The members of each class a cascade can invalidate through their signature: the members files declare, and
    /// the members whose signature references a declaration.
    signature_members: HashMap<Word, Vec<SymbolIdentifier>>,
    /// The members of each class whose signature or body references a declaration.
    referencing_members: HashMap<Word, Vec<SymbolIdentifier>>,
    /// The source files that declare each declaration.
    declared_in: HashMap<SymbolIdentifier, Vec<FileId>>,
    /// Each source file that declares a declaration, whose place here is its bit in a set of source files.
    sources: Vec<FileId>,
    /// The place of each file of `sources`.
    places: HashMap<FileId, usize>,
    /// The sets of source files the walk from a declaration reaches, one bit per place in `sources`, each set held once.
    /// The first is the empty set.
    reached: Vec<Rc<[u64]>>,
    /// The set in `reached` of each declaration the walk leaves through a signature reference or a class's members.
    /// The walk from any other declaration reaches only the files that declare it.
    reaches: HashMap<SymbolIdentifier, usize>,
}

impl<'service> CascadeWalk<'service> {
    fn new(service: &'service IncrementalAnalysisService) -> Self {
        let mut walk = Self {
            service,
            signature: HashMap::default(),
            references: HashMap::default(),
            files: HashMap::default(),
            signature_members: HashMap::default(),
            referencing_members: HashMap::default(),
            declared_in: HashMap::default(),
            sources: Vec::new(),
            places: HashMap::default(),
            reached: vec![Rc::from(Vec::new())],
            reaches: HashMap::default(),
        };

        for edge in service.native_symbol_references.cascade_edges() {
            match edge {
                CascadeEdge::Signature { from, to } | CascadeEdge::Attribute { from, to, signature: true } => {
                    if !walk.signature.contains_key(&from) && !from.1.is_empty() {
                        walk.signature_members.entry(from.0).or_default().push(from);
                    }
                    walk.signature.entry(from).or_default().push(to);
                    walk.add_reference(from, to);
                }
                CascadeEdge::Body { from, to } | CascadeEdge::Attribute { from, to, signature: false } => {
                    walk.add_reference(from, to);
                }
                CascadeEdge::File { file, to } => walk.files.entry(file).or_default().push(to),
                CascadeEdge::Inherits { .. } => {}
            }
        }

        // A library's polyfill of a name the engine builds in never declares it, since the built-in keeps the name, so
        // its file is no input of the code that reads the name.
        for (file_id, signature) in &service.codebase.file_signatures {
            if !service.database.get(file_id).is_ok_and(|file| is_source(&file)) {
                continue;
            }

            for node in signature
                .ast_nodes
                .iter()
                .filter(|node| !node.name.is_empty() && !super::is_kept_built_in(&service.codebase, node))
            {
                walk.declared_in.entry((node.name, empty_word())).or_default().push(*file_id);
                for child in node.children.iter().filter(|child| !child.name.is_empty()) {
                    let member = (node.name, super::member_key(&service.codebase, node.name, child));
                    walk.declared_in.entry(member).or_default().push(*file_id);
                    walk.signature_members.entry(node.name).or_default().push(member);
                }
            }
        }

        // A class alias declares its name, and its signature is its target's, so a file whose code reaches the alias
        // lists the file that declares it and, along the chain of aliases, each file that declares the next name.
        for (alias, target, span) in service.codebase.class_like_alias_declarations() {
            let alias = (alias, empty_word());
            let target = service.codebase.class_key(target);
            walk.signature.entry(alias).or_default().push((target, empty_word()));
            if service.database.get(&span.file_id).is_ok_and(|file| is_source(&file)) {
                walk.declared_in.entry(alias).or_default().push(span.file_id);
            }
        }

        walk.walk();

        walk
    }

    /// Works out the source files the walk from each declaration reaches, as [`Self::signature_changes`] reads them.
    fn walk(&mut self) {
        for file_id in self.declared_in.values().flatten() {
            self.places.entry(*file_id).or_insert_with(|| {
                self.sources.push(*file_id);
                self.sources.len() - 1
            });
        }
        let words = self.sources.len().div_ceil(64);

        let mut nodes: Vec<SymbolIdentifier> = Vec::new();
        let mut index: HashMap<SymbolIdentifier, usize> = HashMap::default();
        let signatures = self.signature.iter().flat_map(|(from, to)| std::iter::once(*from).chain(to.iter().copied()));
        let classes = self
            .signature_members
            .iter()
            .flat_map(|(class, members)| std::iter::once((*class, empty_word())).chain(members.iter().copied()));
        for declaration in signatures.chain(classes) {
            index.entry(declaration).or_insert_with(|| {
                nodes.push(declaration);
                nodes.len() - 1
            });
        }
        let successors: Vec<Vec<usize>> = nodes
            .iter()
            .map(|node| {
                let members = if node.1.is_empty() { self.signature_members.get(&node.0) } else { None };

                self.signature.get(node).into_iter().chain(members).flatten().map(|next| index[next]).collect()
            })
            .collect();

        let parts = strongly_connected_parts(&successors);
        let mut part_of = vec![0; nodes.len()];
        for (part, members) in parts.iter().enumerate() {
            for node in members {
                part_of[*node] = part;
            }
        }
        // A part comes after every part it reaches, so their sets are there when it takes them. A part that declares
        // nothing and reaches one set shares that set, and a part whose set equals one held already shares that one.
        let mut set_of_part: Vec<usize> = Vec::with_capacity(parts.len());
        let mut held: HashMap<Rc<[u64]>, usize> = HashMap::default();
        for (part, members) in parts.iter().enumerate() {
            let mut reached: Vec<usize> = members
                .iter()
                .flat_map(|node| &successors[*node])
                .map(|next| part_of[*next])
                .filter(|next| *next != part)
                .map(|next| set_of_part[next])
                .filter(|set| *set != 0)
                .collect();
            reached.sort_unstable();
            reached.dedup();
            let mut sources = vec![0; words];
            let mut declares = false;
            for file_id in members.iter().filter_map(|node| self.declared_in.get(&nodes[*node])).flatten() {
                add_source(&mut sources, self.places[file_id]);
                declares = true;
            }
            let set = match (declares, reached.as_slice()) {
                (false, []) => 0,
                (false, [set]) => *set,
                _ => {
                    for set in &reached {
                        add_sources(&mut sources, &self.reached[*set]);
                    }
                    match held.get(sources.as_slice()) {
                        Some(set) => *set,
                        None => {
                            let sources: Rc<[u64]> = sources.into();
                            self.reached.push(Rc::clone(&sources));
                            held.insert(sources, self.reached.len() - 1);
                            self.reached.len() - 1
                        }
                    }
                }
            };
            set_of_part.push(set);
        }
        self.reaches = nodes.into_iter().zip(part_of).map(|(node, part)| (node, set_of_part[part])).collect();
    }

    fn add_reference(&mut self, from: SymbolIdentifier, to: SymbolIdentifier) {
        if !self.references.contains_key(&from) && !from.1.is_empty() {
            self.referencing_members.entry(from.0).or_default().push(from);
        }
        self.references.entry(from).or_default().push(to);
    }

    /// Adds to `sources` each source file whose signature edit can change `file_id`'s analyzed code: those that declare
    /// what its code and its declarations reach.
    fn file_changes(&self, file_id: FileId, sources: &mut Vec<u64>) {
        if let Ok(file) = self.service.database.get(&file_id) {
            for referenced in self.files.get(&mago_word::word(file.name.as_ref())).into_iter().flatten() {
                self.signature_changes(*referenced, sources);
            }
        }
        let signature = self.service.codebase.get_file_signature(&file_id);
        for node in signature.iter().flat_map(|signature| &signature.ast_nodes).filter(|node| !node.name.is_empty()) {
            self.changes((node.name, empty_word()), sources);
            for member in self.referencing_members.get(&node.name).into_iter().flatten() {
                self.changes(*member, sources);
            }
            for member in self.signature_members.get(&node.name).into_iter().flatten() {
                self.changes(*member, sources);
            }
        }
    }

    /// The files of `sources`, a set of files one bit per place in `sources`.
    fn files_of(&self, sources: impl IntoIterator<Item = u64>) -> impl Iterator<Item = FileId> {
        sources
            .into_iter()
            .enumerate()
            .flat_map(|(word, mut bits)| {
                std::iter::from_fn(move || {
                    (bits != 0).then(|| {
                        let bit = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        word * 64 + bit
                    })
                })
            })
            .map(|place| self.sources[place])
    }

    /// Adds to `sources` each source file that declares a declaration whose change invalidates `declaration`'s
    /// signature or body.
    fn changes(&self, declaration: SymbolIdentifier, sources: &mut Vec<u64>) {
        self.signature_changes(declaration, sources);
        for referenced in self.references.get(&declaration).into_iter().flatten() {
            self.signature_changes(*referenced, sources);
        }
    }

    /// Adds to `sources` each source file that declares a declaration whose change invalidates `declaration`'s
    /// signature: a declaration whose signature change reaches it through signature references and from members to
    /// their class, and the class of a member whose signature references anything, which marks that member invalid
    /// when the class changes.
    fn signature_changes(&self, declaration: SymbolIdentifier, sources: &mut Vec<u64>) {
        if self.signature.contains_key(&declaration) {
            self.declarers((declaration.0, empty_word()), sources);
        }
        match self.reaches.get(&declaration) {
            Some(set) => add_sources(sources, &self.reached[*set]),
            None => self.declarers(declaration, sources),
        }
    }

    /// Adds to `sources` each source file that declares `declaration`.
    fn declarers(&self, declaration: SymbolIdentifier, sources: &mut Vec<u64>) {
        for file_id in self.declared_in.get(&declaration).into_iter().flatten() {
            add_source(sources, self.places[file_id]);
        }
    }
}

/// The source files whose signature edit can change each file's analyzed code, as the walk over the cascade edges of an
/// analysis's native references gives them, and the plugins' set, which every file reads: what [`Dependencies`] reads.
///
/// The store keeps each set as one blob, in a tree that names each file's set by the file's name, and the plugins' set
/// by [`Self::PLUGINS`], a name no file has, as the analysis's effect summaries tree names each file's summaries. Files
/// with one set share its blob, and a compile reads the blobs of the files it asks for alone.
pub(super) struct ReachedFiles {
    /// The files the walk reaches from each declaration a plugin that registers a provider read, in any callback, as
    /// `code_reads` gives them. A read of a plugin with no provider decides only which issues are reported, never the
    /// lowered code, so it names no input.
    plugins: Arc<[FileId]>,
    sets: ReachedSets,
}

/// Where [`ReachedFiles`] holds each file's set.
enum ReachedSets {
    /// Each file's set as the walk worked it out, by the file's name, each set held once.
    Walked(HashMap<Word, Arc<[FileId]>>),
    /// The tree of `objects` whose `entries` name each file's set, each read from its blob the first time a compile
    /// asks for it, by the blob.
    Stored { objects: Objects, entries: Tree, read: Mutex<HashMap<ObjectId, Arc<[FileId]>>> },
}

impl ReachedFiles {
    /// The name of the tree entry of the plugins' set, which no file's name is.
    const PLUGINS: &'static [u8] = b"";

    /// The sets the walk over the cascade edges of the analysis `service` holds gives every file of its database, and
    /// the plugins' set, each in file order.
    fn walked(service: &IncrementalAnalysisService) -> Self {
        let walk = CascadeWalk::new(service);
        let words = walk.sources.len().div_ceil(64);
        let mut held: HashMap<Vec<u64>, Arc<[FileId]>> = HashMap::default();
        let mut set_of = |sources: Vec<u64>| {
            let set = held.entry(sources).or_insert_with_key(|sources| {
                let mut files: Vec<FileId> = walk.files_of(sources.iter().copied()).collect();
                files.sort_unstable();

                files.into()
            });

            Arc::clone(set)
        };
        let mut sets = HashMap::default();
        for file in service.database.files() {
            let mut sources = vec![0; words];
            walk.file_changes(file.id, &mut sources);
            sets.insert(word(file.name.as_ref()), set_of(sources));
        }
        // A read names a class-like as the extension wrote it, which the codebase keys, spec section 24.
        let mut plugins = vec![0; words];
        for (class, member) in service.plugin_reads() {
            walk.signature_changes((service.codebase.class_key(class), member), &mut plugins);
        }

        Self { plugins: set_of(plugins), sets: ReachedSets::Walked(sets) }
    }

    /// The set of the file named `name`, or none for a file the walk didn't take.
    fn of(&self, name: &[u8]) -> Option<Arc<[FileId]>> {
        match &self.sets {
            ReachedSets::Walked(sets) => sets.get(&word(name)).cloned(),
            ReachedSets::Stored { objects, entries, read } => {
                let (_, blob) = entries.get(name)?;
                let mut read = read.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(set) = read.get(&blob) {
                    return Some(Arc::clone(set));
                }
                let set = reached_set(objects, blob)?;
                read.insert(blob, Arc::clone(&set));

                Some(set)
            }
        }
    }
}

/// The set of files the blob `id` of `objects` holds, when it reads.
fn reached_set(objects: &Objects, id: ObjectId) -> Option<Arc<[FileId]>> {
    let bytes = objects.read_blob(id).ok()?;
    let (files, _) = bincode::serde::decode_from_slice::<Vec<FileId>, _>(&bytes, bincode::config::standard()).ok()?;

    Some(files.into())
}

impl super::StoredAnswer for ReachedFiles {
    fn read(objects: &Objects, id: ObjectId) -> Option<Self> {
        let entries = objects.read_tree(id).ok()?;
        let (_, plugins) = entries.get(Self::PLUGINS)?;
        let plugins = reached_set(objects, plugins)?;
        tracing::debug!("Read the reached files stored for the analysis, {} entries.", entries.len());

        Some(Self {
            plugins,
            sets: ReachedSets::Stored { objects: Objects::at(objects.folder()), entries, read: Mutex::default() },
        })
    }

    fn write(&self, batch: &Batch<'_>) -> Result<ObjectId, OrchestratorError> {
        let mut entries = Tree::new();
        match &self.sets {
            ReachedSets::Walked(sets) => {
                let named = sets.iter().map(|(name, set)| (name.as_bytes(), set));
                let mut blobs: HashMap<*const [FileId], ObjectId> = HashMap::default();
                for (name, set) in named.chain([(Self::PLUGINS, &self.plugins)]) {
                    let blob = match blobs.get(&Arc::as_ptr(set)) {
                        Some(blob) => *blob,
                        None => {
                            let blob = batch.write_blob(&super::encode(&&**set)?).map_err(super::not_stored)?;
                            blobs.insert(Arc::as_ptr(set), blob);

                            blob
                        }
                    };
                    entries.insert(name, Kind::Blob, blob);
                }
            }
            ReachedSets::Stored { objects, entries: stored, .. } => {
                for (name, kind, blob) in stored.iter() {
                    let bytes = objects.read_blob(blob).map_err(super::not_stored)?;
                    entries.insert(name, kind, batch.write_blob(&bytes).map_err(super::not_stored)?);
                }
            }
        }

        batch.write_tree(&entries).map_err(super::not_stored)
    }
}

/// The files whose edit can change each file's code, from the files the cascade walk reaches from it, as
/// [`ReachedFiles`] holds them, and from the files whose bodies it reads.
struct Dependencies<'service> {
    service: &'service IncrementalAnalysisService,
    reached: Arc<ReachedFiles>,
    /// Each file a set of `bodies` holds, whose place here is its bit in the set.
    files: Vec<FileId>,
    /// The place of each file of `files`.
    places: HashMap<FileId, usize>,
    /// The sets of files [`Self::follow_bodies`] works out, one per strongly connected part of the files whose bodies
    /// each file reads.
    bodies: Vec<Vec<u64>>,
    /// The set in `bodies` of each file [`Self::follow_bodies`] took.
    body_sets: HashMap<FileId, usize>,
    /// The declarations each file's top-level code references, by file name, from the native graph's file edges, read
    /// the first time [`Self::top_level_references`] needs them.
    top_level: OnceLock<HashMap<Word, Vec<SymbolIdentifier>>>,
}

impl<'service> Dependencies<'service> {
    /// The dependencies of the analysis `service` holds, whose declarations are named `declarations`, by the files the
    /// cascade walk reaches it gives.
    fn new(service: &'service IncrementalAnalysisService, declarations: ObjectId) -> Self {
        Self {
            service,
            reached: service.cascade(declarations).answer,
            files: Vec::new(),
            places: HashMap::default(),
            bodies: Vec::new(),
            body_sets: HashMap::default(),
            top_level: OnceLock::new(),
        }
    }

    /// The source files the cascade walk reaches from `file_id`, none for a file the database doesn't hold.
    fn reached_from(&self, file_id: FileId) -> Option<Arc<[FileId]>> {
        let file = self.service.database.get(&file_id).ok()?;

        self.reached.of(file.name.as_ref())
    }

    /// The source files other than `file_id` whose signature edit can change `file_id`'s analyzed code: those that
    /// declare what its code and its declarations reach, and what a plugin's reads reach. A set of names its analysis
    /// or a plugin listed is no file's: its key holds the hash of the answer, so only an edit that changes the answer
    /// changes the file.
    fn reached_by(&self, file_id: FileId) -> HashSet<FileId> {
        let own = self.reached_from(file_id);

        self.reached
            .plugins
            .iter()
            .chain(own.iter().flat_map(|set| set.iter()))
            .copied()
            .filter(|source| *source != file_id)
            .collect()
    }

    /// The place of `file_id` in a set of [`Self::bodies`].
    fn place(&mut self, file_id: FileId) -> usize {
        *self.places.entry(file_id).or_insert_with(|| {
            self.files.push(file_id);
            self.files.len() - 1
        })
    }

    /// Works out, once for each of `files` and each file whose bodies they read, as `body_files` lists them by the
    /// file that reads them, the files [`Self::reached_through_bodies`] gives: the files whose bodies it reads along
    /// every chain of such reads, the file itself, and the source files [`Self::reached_by`] gives for each of them. The
    /// files that read each other's bodies form one strongly connected part, and each part's set is its own files'
    /// and that of every part it reads, which comes before it.
    fn follow_bodies(&mut self, files: &[FileId], body_files: &HashMap<FileId, HashSet<FileId>>) {
        let mut nodes: Vec<FileId> = Vec::new();
        let mut index: HashMap<FileId, usize> = HashMap::default();
        let reading = body_files.iter().flat_map(|(file_id, bodies)| std::iter::once(file_id).chain(bodies));
        for file_id in files.iter().chain(reading) {
            index.entry(*file_id).or_insert_with(|| {
                nodes.push(*file_id);
                nodes.len() - 1
            });
        }
        let successors: Vec<Vec<usize>> = nodes
            .iter()
            .map(|file_id| body_files.get(file_id).into_iter().flatten().map(|body| index[body]).collect())
            .collect();

        let parts = strongly_connected_parts(&successors);
        let mut part_of = vec![0; nodes.len()];
        for (part, members) in parts.iter().enumerate() {
            for node in members {
                part_of[*node] = part;
            }
        }
        let mut plugins = Vec::new();
        for file_id in Arc::clone(&self.reached.plugins).iter() {
            let place = self.place(*file_id);
            add_source(&mut plugins, place);
        }
        let mut bodies: Vec<Vec<u64>> = Vec::with_capacity(parts.len());
        for (part, members) in parts.iter().enumerate() {
            let mut sources = plugins.clone();
            for node in members {
                let file_id = nodes[*node];
                let place = self.place(file_id);
                add_source(&mut sources, place);
                for reached in self.reached_from(file_id).iter().flat_map(|set| set.iter()) {
                    let place = self.place(*reached);
                    add_source(&mut sources, place);
                }
            }
            let mut read: Vec<usize> = members
                .iter()
                .flat_map(|node| &successors[*node])
                .map(|next| part_of[*next])
                .filter(|next| *next != part)
                .collect();
            read.sort_unstable();
            read.dedup();
            for next in read {
                add_sources(&mut sources, &bodies[next]);
            }
            bodies.push(sources);
        }
        self.body_sets = nodes.into_iter().zip(part_of).collect();
        self.bodies = bodies;
    }

    /// The files whose edit can change `file_id`'s code, of the files [`Self::follow_bodies`] took: the files whose
    /// bodies it reads along every chain of such reads, the source files whose signature edit can change the analyzed
    /// code of any of them or of `file_id`, and `file_id` itself.
    fn reached_through_bodies(&self, file_id: FileId) -> impl Iterator<Item = FileId> {
        let set = self.body_sets.get(&file_id).map_or(&[][..], |set| self.bodies[*set].as_slice());

        places_of(set).map(|place| self.files[place])
    }

    /// The declarations the top-level code of the file named `name` references, from the native graph's file edges.
    fn top_level_references(&self, name: Word) -> &[SymbolIdentifier] {
        let references = self.top_level.get_or_init(|| {
            let mut references: HashMap<Word, Vec<SymbolIdentifier>> = HashMap::default();
            for edge in self.service.native_symbol_references.cascade_edges() {
                if let CascadeEdge::File { file, to } = edge {
                    references.entry(file).or_default().push(to);
                }
            }

            references
        });

        references.get(&name).map_or(&[], Vec::as_slice)
    }
}

/// The places of `sources`, a set of places one bit per place.
fn places_of(sources: &[u64]) -> impl Iterator<Item = usize> + '_ {
    sources.iter().enumerate().flat_map(|(word, bits)| {
        let mut bits = *bits;
        std::iter::from_fn(move || {
            (bits != 0).then(|| {
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                word * 64 + bit
            })
        })
    })
}

/// Adds the file at `place` to `sources`, a set of files one bit per place, which grows to hold it.
fn add_source(sources: &mut Vec<u64>, place: usize) {
    if sources.len() <= place / 64 {
        sources.resize(place / 64 + 1, 0);
    }
    sources[place / 64] |= 1 << (place % 64);
}

/// Adds every file of `other` to `sources`, each a set of files one bit per place, which grows to hold them.
fn add_sources(sources: &mut Vec<u64>, other: &[u64]) {
    if sources.len() < other.len() {
        sources.resize(other.len(), 0);
    }
    for (bits, other) in sources.iter_mut().zip(other) {
        *bits |= other;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::little_endian_bytes)]
mod tests {
    use std::borrow::Cow;
    use std::path::Path;
    use std::sync::LazyLock;

    use std::collections::BTreeMap;
    use std::collections::BTreeSet;

    use mago_analyzer::plugin::PluginRegistry;
    use mago_analyzer::settings::Settings;
    use mago_codex::diff::CodebaseDiff;
    use mago_codex::metadata::CodebaseMetadata;
    use mago_codex::signature::FileSignature;
    use mago_database::Database;
    use mago_database::DatabaseConfiguration;
    use mago_database::file::FolderNamespace;
    use mago_hash::HashSet;
    use mago_prelude::Prelude;
    use mago_sharp_bridge::unit::header;
    use mago_sharp_bridge::unit::sharp_unit_header;
    use mago_syntax::settings::ParserSettings;

    use super::*;
    use crate::service::PRELUDE;

    static PLUGIN_REGISTRY: LazyLock<Arc<PluginRegistry>> =
        LazyLock::new(|| Arc::new(PluginRegistry::with_library_providers()));

    /// The build ID of the checker the tests compile with.
    const CHECKER: [u8; 16] = *b"the checker's id";

    fn prelude() -> (CodebaseMetadata, SymbolReferences) {
        let Prelude { metadata, symbol_references, .. } = PRELUDE.clone();

        (metadata, symbol_references)
    }

    /// The standard library's `Sharp\System\Environment`, the abstract effect class of the effect `Environment`, at
    /// the library's path, with its `currentDirectory`.
    const ENVIRONMENT: (&str, &str) = (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/System/Environment.sharp",
        "namespace Sharp.System;\n\npublic effect abstract class Environment\n{\n    public abstract string currentDirectory();\n}\n",
    );

    /// A project of files, each a workspace-relative name and its contents. A PHP file under `vendor/` is vendored, and
    /// every other file is a host file, as `mago compile` loads every `.sharp` file. A file under the standard
    /// library's package is the library's, as the loader marks it from the package's `composer.json`, and a file under
    /// `tests/` is a test file, as the loader marks a file of a folder `composer.json` lists under `autoload-dev`.
    fn project(files: &[(&str, &str)]) -> Database<'static> {
        let mut database =
            Database::new(DatabaseConfiguration::new(Path::new("/project"), vec![], vec![], vec![], vec![]));
        for (name, contents) in files {
            let file_type = if name.starts_with("vendor/")
                && Path::new(name).extension().is_some_and(|extension| extension == "php")
            {
                FileType::Vendored
            } else {
                FileType::Host
            };
            let mut file = File::new(
                Cow::Owned(name.as_bytes().to_vec()),
                file_type,
                Some(Path::new("/project").join(name)),
                Cow::Owned(contents.as_bytes().to_vec()),
            );
            file.is_standard_library = name.starts_with("vendor/heyjordanparker/php-sharp-composer/");
            if name.starts_with("tests/") {
                file.folder_namespace = Some(FolderNamespace::Test);
            }
            database.add(file);
        }

        database
    }

    /// The service after a full analysis of `database`.
    fn analyzed(database: &Database<'static>) -> IncrementalAnalysisService {
        analyzed_with(database, Settings::default())
    }

    /// The service after a full analysis of `database` that kept what it gave the lowering of each PHP# file.
    fn analyzed_for_lowering(database: &Database<'static>) -> IncrementalAnalysisService {
        let mut service = IncrementalAnalysisService::new(
            database.read_only(),
            prelude,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        )
        .keeping_lowering_inputs();
        service.analyze().expect("the analysis runs");

        service
    }

    /// The name of each file the compiles of `service` analyzed again to lower it.
    fn analyzed_to_lower(service: &IncrementalAnalysisService) -> BTreeSet<String> {
        let analyzed = service.analyzed_to_lower.lock().expect("no compile panicked while it held the files");

        analyzed
            .iter()
            .map(|file_id| {
                String::from_utf8_lossy(&service.database().get(file_id).expect("the file exists").name).into()
            })
            .collect()
    }

    /// The name of each file the compiles of `service` built the input paths of.
    fn inputs_built(service: &IncrementalAnalysisService) -> BTreeSet<String> {
        let built = service.inputs_built.lock().expect("no compile panicked while it held the files");

        built
            .iter()
            .map(|file_id| {
                String::from_utf8_lossy(&service.database().get(file_id).expect("the file exists").name).into()
            })
            .collect()
    }

    /// The service after a full analysis of `database` under `settings`.
    fn analyzed_with(database: &Database<'static>, settings: Settings) -> IncrementalAnalysisService {
        let mut service = IncrementalAnalysisService::new(
            database.read_only(),
            prelude,
            settings,
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        );
        service.analyze().expect("the analysis runs");

        service
    }

    /// Stamps every input as an empty file, so a test sees which inputs a file has.
    fn empty_stamp(path: &[u8]) -> Result<Option<Input>, DatabaseError> {
        Ok(Some(absent(path)))
    }

    /// The input of `path` stamped absent, as one no file is at.
    fn absent(path: &[u8]) -> Input {
        Input { path: path.to_vec(), size: 0, mtime_ns: 0, hash: [0; 16], declarations_hash: [0; 16] }
    }

    /// Stamps each file of `database` with its size and hash, and `composer.lock` as an empty file.
    fn database_stamp(database: &Database<'static>) -> impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync {
        let database = database.read_only();

        move |path| {
            if path == b"composer.lock" {
                return empty_stamp(path);
            }

            Ok(database.get(&FileId::new(path)).ok().map(|file| Input {
                path: path.to_vec(),
                size: u64::from(file.size),
                mtime_ns: 0,
                hash: file.source_hash(),
                declarations_hash: [0; 16],
            }))
        }
    }

    /// Proves every law, as a Lean step that refuses nothing.
    fn proved(
        _: Vec<Arc<Translation>>,
        _: &Reach,
        _: &HashSet<FileId>,
    ) -> std::io::Result<HashMap<FileId, IssueCollection>> {
        Ok(HashMap::default())
    }

    /// No compiled file, as a compile with no `.sharp` folder finds.
    fn uncompiled(_: &File) -> Result<Option<Vec<u8>>, DatabaseError> {
        Ok(None)
    }

    /// The bytes of a compiled file, which a compile into no folder gives back as they are.
    fn unwritten(_: &File, bytes: Vec<u8>) -> Vec<u8> {
        bytes
    }

    /// Each compilation of a compile of `service` that keeps no file, as the first compile of a project runs.
    fn fresh(
        service: &mut IncrementalAnalysisService,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
        standard_library: &Library,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<Vec<(FileId, Compilation)>, OrchestratorError> {
        let folder =
            Folder { last: CompiledFiles::default(), compiled: &uncompiled, intact: &mut |_| false, write: &unwritten };

        service.compile(folder, None, stamp, check, standard_library, refusing).map(|((compiled, _), _)| compiled)
    }

    /// Each compiled file of `service` by its name.
    fn compile(
        service: &mut IncrementalAnalysisService,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
    ) -> std::collections::BTreeMap<String, Compilation> {
        compile_refusing(service, stamp, |issues| issues)
    }

    /// [`compile`], where the errors `refusing` keeps refuse their files, as the hosts' compile keeps none of them.
    fn compile_refusing(
        service: &mut IncrementalAnalysisService,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> std::collections::BTreeMap<String, Compilation> {
        let compiled = fresh(service, stamp, proved, &Library::default(), refusing).expect("the compile runs");
        let database = service.database();

        compiled
            .into_iter()
            .map(|(file_id, compilation)| {
                (
                    String::from_utf8_lossy(&database.get(&file_id).expect("a compiled file exists").name).into_owned(),
                    compilation,
                )
            })
            .collect()
    }

    /// The `.sharpc` bytes of the accepted file `name`.
    fn accepted<'compiled>(
        compiled: &'compiled std::collections::BTreeMap<String, Compilation>,
        name: &str,
    ) -> &'compiled [u8] {
        match compiled.get(name) {
            Some(Compilation::Accepted(bytes)) => bytes,
            other => panic!("{name} is not accepted: {other:?}"),
        }
    }

    fn compiled_key(bytes: &[u8]) -> [u8; 16] {
        header(bytes).expect("the header is valid").key
    }

    /// Each input a `.sharpc` file lists, read at the offsets `sharp_unit.h` gives.
    fn inputs(bytes: &[u8]) -> Vec<Input> {
        let word = |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let (count, nodes, children) = (
            word(std::mem::offset_of!(sharp_unit_header, input_count)),
            word(std::mem::offset_of!(sharp_unit_header, node_count)),
            word(std::mem::offset_of!(sharp_unit_header, children_count)),
        );
        let header = size_of::<sharp_unit_header>();
        let texts = header + 56 * count + 56 * nodes + 4 * children;

        (0..count)
            .map(|index| {
                let input = header + 56 * index;
                let (offset, length) = (word(input), word(input + 4));

                Input {
                    path: bytes[texts + offset..texts + offset + length].to_vec(),
                    size: u64::from_le_bytes(bytes[input + 8..input + 16].try_into().unwrap()),
                    mtime_ns: i64::from_le_bytes(bytes[input + 16..input + 24].try_into().unwrap()),
                    hash: bytes[input + 24..input + 40].try_into().unwrap(),
                    declarations_hash: bytes[input + 40..input + 56].try_into().unwrap(),
                }
            })
            .collect()
    }

    fn input_paths(bytes: &[u8]) -> Vec<String> {
        inputs(bytes).into_iter().map(|input| String::from_utf8_lossy(&input.path).into_owned()).collect()
    }

    fn messages(issues: &IssueCollection) -> Vec<String> {
        let mut messages: Vec<String> = issues.iter().map(|issue| issue.message.clone()).collect();
        messages.sort_unstable();
        messages
    }

    const ORDER: &str = "namespace App;\n\npublic class Order\n{\n    public int total(int extra)\n    {\n        return extra + 1;\n    }\n}\n";

    /// A compiled file names no checker build, so a compile by another build of a tree whose code no change reached
    /// writes each file's compiled bytes as the last build wrote them, and an upgrade writes no compiled file again.
    #[test]
    fn an_upgrade_that_changes_no_compiled_code_compiles_the_same_bytes() {
        let database = project(&[("app/Order.sharp", ORDER)]);
        let mut service = analyzed(&database);
        let library = Library { native_fingerprint: [0x2d; 16], version: b"0.3.2".to_vec() };
        let mut compile = || {
            let folder = Folder {
                last: CompiledFiles::default(),
                compiled: &uncompiled,
                intact: &mut |_| false,
                write: &unwritten,
            };

            service
                .compile(folder, None, empty_stamp, proved, &library, |issues| issues)
                .map(|((compiled, _), _)| compiled)
                .expect("the compile runs")
                .into_iter()
                .map(|(file_id, compilation)| match compilation {
                    Compilation::Accepted(bytes) => (file_id, bytes),
                    _ => panic!("{file_id:?} is not accepted"),
                })
                .collect::<Vec<_>>()
        };

        let before = compile();
        let after = compile();

        assert_eq!(before.len(), 1);
        assert_eq!(after, before);
    }

    #[test]
    fn an_accepted_file_compiles_to_bytes_whose_header_names_its_source() {
        let database = project(&[("app/Order.sharp", ORDER)]);
        let mut service = analyzed(&database);
        let library = Library { native_fingerprint: [0x2d; 16], version: b"0.3.2".to_vec() };

        let compiled = fresh(&mut service, empty_stamp, proved, &library, |issues| issues).expect("the compile runs");

        assert_eq!(compiled.len(), 1, "{compiled:?}");
        let (file_id, Compilation::Accepted(bytes)) = &compiled[0] else {
            panic!("app/Order.sharp is refused: {compiled:?}");
        };
        assert_eq!(*file_id, FileId::new(b"app/Order.sharp"));
        let header = header(bytes).expect("the header is valid");
        assert_eq!(header.source_hash, source_hash(ORDER.as_bytes()));
        assert_eq!(header.source_size, ORDER.len() as u64);
    }

    #[test]
    fn a_file_with_a_type_error_is_refused_with_its_errors_and_a_php_file_gets_no_compiled_file() {
        let broken = "namespace App;\n\npublic class Broken\n{\n    public int total()\n    {\n        return \"one\";\n    }\n}\n";
        let database = project(&[
            ("app/Order.sharp", ORDER),
            ("app/Broken.sharp", broken),
            ("lib/Legacy.php", "<?php\n\nnamespace Lib;\n\nfinal class Legacy {}\n"),
        ]);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        assert_eq!(compiled.keys().collect::<Vec<_>>(), ["app/Broken.sharp", "app/Order.sharp"]);
        accepted(&compiled, "app/Order.sharp");
        let Some(Compilation::Refused(errors)) = compiled.get("app/Broken.sharp") else {
            panic!("app/Broken.sharp is not refused: {compiled:?}");
        };
        assert!(!errors.is_empty());
        assert!(errors.iter().all(|issue| issue.level == Level::Error), "{errors:?}");
    }

    /// Spec section 27: the hosts' compile, whose errors refuse no file, lowers code with errors as written, as `tsc`
    /// emits despite type errors, so a host still loads the project while it has type errors. Each of `files` holds an
    /// error, so the compile whose errors refuse their files refuses each, and the hosts' compile accepts each, beside
    /// `app/Order.sharp`, which some of them call.
    fn assert_lowered_despite_errors(files: &[(&str, &str)]) {
        let database = project(&files.iter().copied().chain([("app/Order.sharp", ORDER)]).collect::<Vec<_>>());
        let mut service = analyzed(&database);

        let refused = compile(&mut service, empty_stamp);
        let lowered = compile_refusing(&mut service, empty_stamp, |_| IssueCollection::default());

        let unrefused: Vec<&str> = files
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| !matches!(refused.get(*name), Some(Compilation::Refused(_))))
            .collect();
        let unlowered: Vec<(&str, Option<&Compilation>)> = files
            .iter()
            .map(|(name, _)| (*name, lowered.get(*name)))
            .filter(|(_, compilation)| !matches!(compilation, Some(Compilation::Accepted(_))))
            .collect();
        assert!(unrefused.is_empty(), "these hold no error: {unrefused:?}");
        assert!(unlowered.is_empty(), "the hosts' compile doesn't lower these: {unlowered:#?}");
    }

    /// A `Map` spread into a `List` literal is the error `invalid-array-element`, which refuses its file. The hosts'
    /// compile lowers it as the `List` literal written, `[...$counts, 'soup']`, PHP's runtime spread, where its lowering
    /// panicked with "the checker refuses a `List` element in a `Map` literal".
    #[test]
    fn a_map_spread_into_a_list_literal_lowers_as_written_despite_its_error() {
        let menu = "namespace App;\n\npublic class Menu\n{\n    public List<int|string> names(Map<string, int> counts)\n    {\n        return [...counts, \"soup\"];\n    }\n}\n";
        let database = project(&[("app/Menu.sharp", menu)]);
        let mut service = analyzed(&database);

        let refused = compile(&mut service, empty_stamp);

        let Some(Compilation::Refused(errors)) = refused.get("app/Menu.sharp") else {
            panic!("app/Menu.sharp is not refused: {refused:?}");
        };
        assert!(errors.iter().any(|issue| issue.code.as_deref() == Some("invalid-array-element")), "{errors:?}");
        assert_lowered_despite_errors(&[("app/Menu.sharp", menu)]);
    }

    /// A literal of values and entries is no `List` and no `Map`, and lowers as the PHP array literal written, where its
    /// lowering panicked with "the checker refuses a `List` element in a `Map` literal" and "the checker refuses a `Map`
    /// entry in a `List` literal".
    #[test]
    fn a_literal_of_values_and_entries_lowers_as_written_despite_its_error() {
        assert_lowered_despite_errors(&[
            (
                "app/Keyed.sharp",
                "namespace App;\n\npublic class Keyed\n{\n    public List<int> a() => [\"a\": 1, 2];\n}\n",
            ),
            (
                "app/Listed.sharp",
                "namespace App;\n\npublic class Listed\n{\n    public List<int> a() => [1, \"a\": 2];\n}\n",
            ),
            (
                "app/Mapped.sharp",
                "namespace App;\n\npublic class Mapped\n{\n    public Map<string, int> a() => [\"a\": 1, 2];\n}\n",
            ),
        ]);
    }

    /// A call the analysis resolves to nothing, of a method no class declares, lowers as the PHP call written, where its
    /// lowering panicked with "the analysis records what each call of a file the checker accepted runs".
    #[test]
    fn a_call_the_analysis_resolves_to_nothing_lowers_as_written_despite_its_error() {
        assert_lowered_despite_errors(&[
            (
                "app/Missing.sharp",
                "namespace App;\n\npublic class Missing\n{\n    public int a() => this.nope(1 + 2);\n}\n",
            ),
            (
                "app/Lambda.sharp",
                "namespace App;\n\npublic class Lambda\n{\n    public int a() => this.nope(x => x + 1);\n}\n",
            ),
            (
                "app/Unbound.sharp",
                "namespace App;\n\npublic class Unbound\n{\n    public int a() => Order.nope(1 + 2);\n}\n",
            ),
        ]);
    }

    /// The arguments of a call on a class no file declares, or on the parent of a class with none, are analyzed as
    /// any call's are, so they lower as written beside the call. The call's lowering panicked as any call's the
    /// analysis resolves to nothing did, and its arguments' then panicked with "the analysis types every expression of
    /// a file the checker accepted".
    #[test]
    fn the_arguments_of_a_call_on_an_unknown_class_lower_as_written_despite_its_error() {
        assert_lowered_despite_errors(&[
            (
                "app/Unknown.sharp",
                "namespace App;\n\npublic class Unknown\n{\n    public int a() => Nope.run(1 + 2);\n}\n",
            ),
            (
                "app/Passed.sharp",
                "namespace App;\n\npublic class Passed\n{\n    public int a() => Nope.run(x => x + 1);\n}\n",
            ),
            (
                "app/Orphan.sharp",
                "namespace App;\n\npublic class Orphan\n{\n    public int a() => parent.nope(1 + 2);\n}\n",
            ),
        ]);
    }

    /// A read or a write of a member no class declares lowers as written, a property of that name, or a constant read
    /// through a class, where its lowering panicked with "the checker refuses `App\Read.missing`, which names no
    /// member" and "a class's member read names a static member".
    #[test]
    fn a_member_no_class_declares_lowers_as_written_despite_its_error() {
        assert_lowered_despite_errors(&[
            ("app/Read.sharp", "namespace App;\n\npublic class Read\n{\n    public int a() => this.missing + 1;\n}\n"),
            (
                "app/Written.sharp",
                "namespace App;\n\npublic class Written\n{\n    public void a() { this.missing = 1 + 2; }\n}\n",
            ),
            (
                "app/Nested.sharp",
                "namespace App;\n\npublic class Nested\n{\n    public int a() => Nope.Inner.run(1 + 2);\n}\n",
            ),
            (
                "app/Caught.sharp",
                "namespace App;\n\npublic class Caught\n{\n    public int a() { try { return 1; } catch (Nope e) { return e.code; } }\n}\n",
            ),
        ]);
    }

    /// A class no file declares, as a parameter's type or in a class-like's header, lowers as its name written, which
    /// PHP finds no class of when it runs, where its lowering panicked with "the analyzer refuses a type PHP# can't
    /// write" and "the checker refuses the unknown class `App\Nope`".
    #[test]
    fn an_unknown_class_lowers_as_its_name_despite_its_error() {
        assert_lowered_despite_errors(&[
            ("app/Typed.sharp", "namespace App;\n\npublic class Typed\n{\n    public int a(T v) => v.run();\n}\n"),
            ("app/Child.sharp", "namespace App;\n\npublic class Child : Nope\n{\n}\n"),
            ("app/Both.sharp", "namespace App;\n\npublic class Both : Order, Nope\n{\n}\n"),
            ("app/Shaped.sharp", "namespace App;\n\npublic struct Shaped : Nope\n{\n}\n"),
            ("app/Contract.sharp", "namespace App;\n\npublic interface Contract : Nope\n{\n}\n"),
        ]);
    }

    /// The errors that refuse `source`, as `app/Shape.sharp`, in the hosts' compile, each as `code: message`.
    fn refused_for_the_hosts(source: &str) -> Vec<String> {
        let database = project(&[("app/Shape.sharp", source)]);
        let mut service = analyzed(&database);

        let compiled = compile_refusing(&mut service, empty_stamp, |_| IssueCollection::default());

        let Some(Compilation::Refused(errors)) = compiled.get("app/Shape.sharp") else {
            panic!("app/Shape.sharp is not refused: {compiled:?}");
        };
        errors.iter().map(|issue| format!("{}: {}", issue.code.as_deref().unwrap_or("none"), issue.message)).collect()
    }

    /// Spec section 27: a file whose code isn't PHP# doesn't lower, so the hosts' compile refuses it by its language
    /// errors alone, as a missing element in a `List` literal, which the lowering panicked on.
    #[test]
    fn a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts() {
        assert_eq!(
            refused_for_the_hosts(
                "namespace App;\n\npublic class Shape\n{\n    public List<int> a() => [1, , 2];\n}\n"
            ),
            ["parse: Unexpected `,`"]
        );
    }

    /// As [`a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts`]: `static`, which PHP#
    /// doesn't write, as a call's receiver.
    #[test]
    fn a_call_on_static_is_refused_by_its_parse_error_for_the_hosts() {
        assert_eq!(
            refused_for_the_hosts(
                "namespace App;\n\npublic class Shape\n{\n    public int a() => static.nope(1 + 2);\n}\n"
            ),
            ["parse: Unexpected `static`"]
        );
    }

    /// As [`a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts`]: a write to a name that
    /// names no local, which the semantic checks refuse.
    #[test]
    fn a_write_to_a_constant_is_refused_by_its_semantics_error_for_the_hosts() {
        assert_eq!(
            refused_for_the_hosts(
                "namespace App;\n\npublic class Shape\n{\n    public void a() { nope = 1 + 2; }\n}\n"
            ),
            ["semantics: `nope` can't be written to."]
        );
    }

    /// As [`a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts`]: a type parameter in a
    /// class's header, where its lowering panicked with "the checker refuses the unknown class `T`".
    #[test]
    fn a_type_parameter_in_a_header_is_refused_by_its_semantics_error_for_the_hosts() {
        assert_eq!(
            refused_for_the_hosts("namespace App;\n\npublic class Shape<T> : T\n{\n}\n"),
            [
                "semantics: A header names classes and interfaces, and `T` is neither: list a class or an interface, as in `: DatabaseEntity, Linkable`."
            ]
        );
    }

    /// Spec section 7: the analysis reads no statement after one that ends its block, so it types none of their
    /// expressions, and the hosts' compile refuses the file by its `unevaluated-code` error, as it refuses a file that
    /// doesn't parse, where the lowering of the comparison after the `return` panicked on its untyped call.
    #[test]
    fn a_statement_that_never_runs_is_refused_by_its_unevaluated_code_error_for_the_hosts() {
        assert_eq!(
            refused_for_the_hosts(concat!(
                "namespace App;\n\npublic class Shape\n{\n    public static int count(string name) => 1;\n\n",
                "    public void each(List<int> items, Function<void(List<int>)> visit)\n    {\n        visit(items);\n    }\n\n",
                "    public void run(List<int> items)\n    {\n        this.each(items, (List<int> values) => {\n",
                "            for (const value of values) {\n                return;\n",
                "                if (Shape.count(\"a\") == value) {\n                    Shape.count(\"b\");\n                }\n",
                "            }\n        });\n    }\n}\n",
            )),
            ["unevaluated-code: This statement never runs, because line 16 ends the block."]
        );
    }

    /// A panic's text is its `&str` or `String`, as `std` prints it, and the internal compiler error that refuses its
    /// file names the file and that text, a defect of the compiler, never of the file.
    #[test]
    fn an_internal_compiler_error_names_its_file_and_the_panic_s_text() {
        let file = File::ephemeral(Cow::Borrowed(b"app/Menu.sharp"), Cow::Borrowed(b""));
        let message = |panic: &(dyn std::any::Any + Send)| internal_compiler_error(&file, panic).message;

        assert_eq!(message(&"boom"), "Internal compiler error: the lowering of app/Menu.sharp panicked: boom");
        assert_eq!(
            message(&"boom".to_owned()),
            "Internal compiler error: the lowering of app/Menu.sharp panicked: boom"
        );
        assert_eq!(
            message(&1),
            "Internal compiler error: the lowering of app/Menu.sharp panicked: a panic with no text"
        );
        assert_eq!(internal_compiler_error(&file, &"boom").code.as_deref(), Some(INTERNAL_COMPILER_ERROR));
    }

    /// Spec section 11: a type parameter's bound is a class or an interface, so `Any?` is a refused bound, which bounds
    /// nothing, and its one error is its own file's. A file that creates the class has none, and compiles.
    #[test]
    fn a_file_that_creates_a_class_whose_bound_is_refused_compiles_and_the_class_s_file_is_refused() {
        let boxed = "namespace App;\n\npublic class Box<T : Any?>\n{\n    public Box(public T item { get; })\n    {\n    }\n}\n";
        let packer = "namespace App;\n\npublic class Packer\n{\n    public Box<int> pack()\n    {\n        return new Box<int>(1);\n    }\n}\n";
        let database = project(&[("app/Box.sharp", boxed), ("app/Packer.sharp", packer)]);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        accepted(&compiled, "app/Packer.sharp");
        let Some(Compilation::Refused(errors)) = compiled.get("app/Box.sharp") else {
            panic!("app/Box.sharp is not refused: {compiled:?}");
        };
        assert!(!errors.is_empty());
    }

    const MONEY: &str = "namespace App;\n\npublic class Money\n{\n    public const int CENTS = 100;\n\n    public int amount()\n    {\n        return 1;\n    }\n}\n";
    const ORDER_OF_MONEY: &str = "namespace App;\n\nimport Acme.Tax;\nimport Lib.Rate;\n\npublic class Order\n{\n    public int total(Money money)\n    {\n        return money.amount() + Rate.percent() + Tax.rate();\n    }\n}\n";
    const CASH: &str = "namespace App;\n\npublic class Cash : Money\n{\n}\n";
    const RATES: &str = "namespace App;\n\npublic class Rates\n{\n    public int cents()\n    {\n        return Money.CENTS;\n    }\n}\n";
    const UNRELATED: &str =
        "namespace App;\n\npublic class Unrelated\n{\n    public int one()\n    {\n        return 1;\n    }\n}\n";
    const RATE: &str = "<?php\n\nnamespace Lib;\n\nfinal class Rate\n{\n    public static function percent(): int\n    {\n        return 5;\n    }\n}\n";
    const TAX: &str = "<?php\n\nnamespace Acme;\n\nfinal class Tax\n{\n    public static function rate(): int\n    {\n        return 2;\n    }\n}\n";

    /// The project the input and key tests edit.
    fn shop(money: &str, rate: &str) -> Vec<(&'static str, String)> {
        vec![
            ("app/Money.sharp", money.to_string()),
            ("app/Order.sharp", ORDER_OF_MONEY.to_string()),
            ("app/Cash.sharp", CASH.to_string()),
            ("app/Rates.sharp", RATES.to_string()),
            ("app/Unrelated.sharp", UNRELATED.to_string()),
            ("lib/Rate.php", rate.to_string()),
            (
                "app/Stubs/Shop.sharp",
                "namespace App.Stubs;\n\nimport Acme.Tax;\nimport Lib.Rate;\n\nextern Rate uses none;\nextern Tax uses none;\n".to_string(),
            ),
            ("vendor/acme/tax/src/Tax.php", TAX.to_string()),
        ]
    }

    fn shop_project(files: &[(&'static str, String)]) -> Database<'static> {
        project(&files.iter().map(|(name, contents)| (*name, contents.as_str())).collect::<Vec<_>>())
    }

    #[test]
    fn a_file_names_its_source_its_namespaces_module_files_and_each_file_whose_edit_reanalyzes_it() {
        let database = shop_project(&shop(MONEY, RATE));
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Order.sharp")),
            ["app/Module.sharp", "app/Money.sharp", "app/Order.sharp", "lib/Rate.php"],
            "a vendor file is left to composer.lock"
        );
        assert_eq!(
            input_paths(accepted(&compiled, "app/Unrelated.sharp")),
            ["app/Module.sharp", "app/Unrelated.sharp"]
        );
    }

    #[test]
    fn a_standard_library_file_names_its_own_source_alone() {
        let database = project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)]);

        let compiled = compile(&mut analyzed(&database), empty_stamp);

        // PHP# compiles the library at its release, so its file is stale only when its own source changes.
        assert_eq!(input_paths(accepted(&compiled, TEXT_PATH)), [TEXT_PATH]);
    }

    #[test]
    fn an_input_no_file_is_at_is_stored_absent_as_an_all_zero_stamp() {
        let database = project(&[("app/Order.sharp", ORDER)]);

        let compiled = compile(&mut analyzed(&database), database_stamp(&database));

        assert_eq!(
            inputs(accepted(&compiled, "app/Order.sharp")),
            [
                absent(b"app/Module.sharp"),
                Input {
                    path: b"app/Order.sharp".to_vec(),
                    size: ORDER.len() as u64,
                    mtime_ns: 0,
                    hash: source_hash(ORDER.as_bytes()),
                    declarations_hash: [0; 16],
                },
            ]
        );
    }

    #[test]
    fn an_edit_to_a_source_changes_only_its_own_input_in_its_compiled_file() {
        let edited = ORDER_OF_MONEY.replace("Tax.rate()", "Tax.rate() + 1");
        let mut files = shop(MONEY, RATE);
        for (name, contents) in &mut files {
            if *name == "app/Order.sharp" {
                contents.clone_from(&edited);
            }
        }
        let before = shop_project(&shop(MONEY, RATE));
        let after = shop_project(&files);

        let before_compiled = compile(&mut analyzed(&before), database_stamp(&before));
        let after_compiled = compile(&mut analyzed(&after), database_stamp(&after));

        let changed: Vec<Input> = inputs(accepted(&after_compiled, "app/Order.sharp"))
            .into_iter()
            .filter(|input| !inputs(accepted(&before_compiled, "app/Order.sharp")).contains(input))
            .collect();
        assert_eq!(
            changed,
            [Input {
                path: b"app/Order.sharp".to_vec(),
                size: edited.len() as u64,
                mtime_ns: 0,
                hash: source_hash(edited.as_bytes()),
                declarations_hash: [0; 16],
            }]
        );
    }

    /// A PHP# file that reads `Lib\Rate` through its alias `Lib\Pace`.
    const PACED: &str = "namespace App;\n\nimport Lib.Pace;\n\npublic class Paced\n{\n    public int percent()\n    {\n        return Pace.percent();\n    }\n}\n";

    #[test]
    fn a_file_that_declares_a_class_alias_is_an_input_of_each_file_that_reads_the_alias() {
        let mut files = shop(MONEY, RATE);
        files.push(("lib/aliases.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'Lib\\\\Pace');\n".to_string()));
        files.push(("app/Paced.sharp", PACED.to_string()));
        let database = shop_project(&files);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Paced.sharp")),
            ["app/Module.sharp", "app/Paced.sharp", "lib/Rate.php", "lib/aliases.php"]
        );
        assert_eq!(
            input_paths(accepted(&compiled, "app/Unrelated.sharp")),
            ["app/Module.sharp", "app/Unrelated.sharp"]
        );
    }

    /// A PHP# file that names `Lib\Pace` only as a parameter type.
    const FITTED: &str = "namespace App;\n\nimport Lib.Pace;\n\npublic class Fitted\n{\n    public int fits(Pace pace)\n    {\n        return 1;\n    }\n}\n";

    #[test]
    fn a_file_that_reads_an_alias_of_an_alias_lists_the_file_of_each_alias_and_of_the_class_it_names() {
        let mut files = shop(MONEY, RATE);
        files.push(("lib/aliases.php", "<?php\n\nclass_alias('Lib\\\\Rapid', 'Lib\\\\Pace');\n".to_string()));
        files.push(("lib/rapid.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'Lib\\\\Rapid');\n".to_string()));
        files.push(("app/Paced.sharp", PACED.to_string()));
        files.push(("app/Fitted.sharp", FITTED.to_string()));
        let database = shop_project(&files);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Paced.sharp")),
            ["app/Module.sharp", "app/Paced.sharp", "lib/Rate.php", "lib/aliases.php", "lib/rapid.php"]
        );
        assert_eq!(
            input_paths(accepted(&compiled, "app/Fitted.sharp")),
            ["app/Fitted.sharp", "app/Module.sharp", "lib/Rate.php", "lib/aliases.php", "lib/rapid.php"]
        );
    }

    /// A file that names `App\Pace` by its bare name in its own namespace, `App`, with no import, in a call and in a
    /// parameter type, where `App\Pace` is an alias of `Lib\Rate`.
    #[test]
    fn a_file_that_names_an_alias_of_its_own_namespace_with_no_import_lists_the_file_of_the_alias() {
        let mut files = shop(MONEY, RATE);
        files.push(("lib/aliases.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'App\\\\Pace');\n".to_string()));
        files.push((
            "app/Bare.sharp",
            "namespace App;\n\npublic class Bare\n{\n    public int percent()\n    {\n        return Pace.percent();\n    }\n}\n"
                .to_string(),
        ));
        files.push((
            "app/BareFit.sharp",
            "namespace App;\n\npublic class BareFit\n{\n    public int fits(Pace pace)\n    {\n        return 1;\n    }\n}\n"
                .to_string(),
        ));
        let database = shop_project(&files);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Bare.sharp")),
            ["app/Bare.sharp", "app/Module.sharp", "lib/Rate.php", "lib/aliases.php"]
        );
        assert_eq!(
            input_paths(accepted(&compiled, "app/BareFit.sharp")),
            ["app/BareFit.sharp", "app/Module.sharp", "lib/Rate.php", "lib/aliases.php"]
        );
    }

    /// A library's polyfill of a function the engine builds in, as `if (!function_exists('str_starts_with'))` declares,
    /// never runs beside the engine's own, so its file is no input of a file whose code calls the function, here through
    /// the standard library's `startsWith`. A library's polyfill of a function with no built-in of its name, as
    /// `shop_label`, declares the function, so its file is an input.
    #[test]
    fn a_polyfill_of_a_built_in_function_is_no_input_and_one_of_a_library_function_is() {
        let database = project(&[
            (
                "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/StringMembers.sharp",
                "namespace Sharp.Text;\n\npublic static class StringMembers\n{\n    extension(string text)\n    {\n        public bool startsWith(string prefix) => global.str_starts_with(text, prefix);\n    }\n}\n",
            ),
            (
                "app/Prefix.sharp",
                "namespace App;\n\nimport Lib;\n\npublic class Prefix\n{\n    public bool starts() => \"ab\".startsWith(\"a\");\n\n    public string label() => Lib.shop_label(\"a\");\n}\n",
            ),
            (
                "app/Externs.sharp",
                "namespace App;\n\nimport Lib;\n\nextern namespace Lib for shop_label;\n\nextern Lib.shop_label uses none;\n",
            ),
            (
                "lib/polyfills.php",
                "<?php\n\nif (!function_exists('str_starts_with')) {\n    function str_starts_with($haystack, $needle) {\n        return true;\n    }\n}\n",
            ),
            (
                "lib/helpers.php",
                "<?php\n\nif (!function_exists('shop_label')) {\n    function shop_label(string $name): string {\n        return $name;\n    }\n}\n",
            ),
        ]);

        let compiled = compile(&mut analyzed(&database), empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Prefix.sharp")),
            ["app/*.sharp", "app/Externs.sharp", "app/Module.sharp", "app/Prefix.sharp", "lib/helpers.php"]
        );
    }

    /// A library's polyfill of a function the engine builds in never stands for the function, since the codebase keeps
    /// the built-in, so an edit of the polyfill changes no caller's result: its body, its return type changed, or its
    /// return type dropped, which takes the polyfill's return from its body. `mago analyze --watch` analyzes the
    /// polyfill's file alone after each, and reports what a full analysis reports.
    #[test]
    fn an_edit_of_a_polyfill_of_a_built_in_function_analyzes_the_polyfill_alone() {
        let polyfill = |returned: &str, body: &str| {
            format!(
                "<?php\n\nif (!function_exists('str_starts_with')) {{\n    function str_starts_with(string $haystack, string $needle){returned}\n    {{\n        return {body};\n    }}\n}}\n"
            )
        };
        let caller =
            |name: &str| format!("<?php\n\nfunction {name}(): bool\n{{\n    return str_starts_with('ab', 'a');\n}}\n");
        let files = |returned: &str, body: &str| {
            project(&[
                ("lib/polyfills.php", polyfill(returned, body).as_str()),
                ("app/first.php", caller("first").as_str()),
                ("app/second.php", caller("second").as_str()),
            ])
        };
        let messages = |service: &IncrementalAnalysisService| {
            let mut messages: Vec<String> =
                service.collect_all_issues().iter().map(|issue| issue.message.clone()).collect();
            messages.sort();

            messages
        };

        let mut warm = analyzed(&files(": bool", "true"));
        for (returned, body) in [(": bool", "false"), (": int", "1"), ("", "false")] {
            let edited = files(returned, body);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");

            assert_eq!(
                warm.analyzed_files,
                HashSet::from_iter([FileId::new(b"lib/polyfills.php")]),
                "the polyfill `{returned}` returning `{body}`"
            );
            assert_eq!(messages(&warm), messages(&analyzed(&edited)));
        }
    }

    /// Spec section 22: a class's `use` names its header's traits and the `Defaults` trait of each interface with a
    /// default body, so the file of each is an input. A header trait that turns into an interface, or an interface
    /// that gains or loses its last default body, leaves the compiled class stale.
    #[test]
    fn a_class_lists_the_files_of_its_header_traits_and_of_its_interfaces_default_bodies_as_inputs() {
        let database = project(&[
            ("app/Page.sharp", "namespace App;\n\npublic class Page : HasSlug, HasDesign\n{\n}\n"),
            (
                "app/HasSlug.php",
                "<?php\n\nnamespace App;\n\ntrait HasSlug\n{\n    public function slug(): string\n    {\n        return 'slug';\n    }\n}\n",
            ),
            (
                "app/HasDesign.sharp",
                "namespace App;\n\npublic interface HasDesign\n{\n    string designKey() => \"design\";\n}\n",
            ),
        ]);

        let compiled = compile(&mut analyzed(&database), empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Page.sharp")),
            ["app/HasDesign.sharp", "app/HasSlug.php", "app/Module.sharp", "app/Page.sharp"]
        );
    }

    #[test]
    fn each_input_is_stamped_once_however_many_files_name_it() {
        let database = shop_project(&shop(MONEY, RATE));
        let mut service = analyzed(&database);
        let stamped: std::sync::Mutex<std::collections::BTreeMap<Vec<u8>, usize>> = std::sync::Mutex::default();

        compile(&mut service, |path| {
            *stamped.lock().unwrap().entry(path.to_vec()).or_default() += 1;
            empty_stamp(path)
        });
        let stamped = stamped.into_inner().unwrap();

        assert!(stamped.contains_key(b"app/Money.sharp".as_slice()), "{stamped:?}");
        assert!(stamped.values().all(|count| *count == 1), "{stamped:?}");
    }

    #[test]
    fn a_signature_edit_in_a_dependency_gives_its_dependents_new_keys() {
        let before = shop_project(&shop(MONEY, RATE));
        let after = shop_project(&shop(&MONEY.replace("int amount()", "int amount(int scale = 1)"), RATE));

        let before = compile(&mut analyzed(&before), empty_stamp);
        let after = compile(&mut analyzed(&after), empty_stamp);

        for dependent in ["app/Order.sharp", "app/Cash.sharp"] {
            assert_ne!(
                compiled_key(accepted(&before, dependent)),
                compiled_key(accepted(&after, dependent)),
                "{dependent}"
            );
        }
        assert_eq!(
            compiled_key(accepted(&before, "app/Unrelated.sharp")),
            compiled_key(accepted(&after, "app/Unrelated.sharp"))
        );
    }

    #[test]
    fn a_body_edit_that_keeps_the_return_refreshes_the_dependents_stamps_and_keeps_their_keys() {
        let before = shop_project(&shop(MONEY, RATE));
        let after = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));

        let before_compiled = compile(&mut analyzed(&before), database_stamp(&before));
        let after_compiled = compile(&mut analyzed(&after), database_stamp(&after));

        let order_before = accepted(&before_compiled, "app/Order.sharp");
        let order_after = accepted(&after_compiled, "app/Order.sharp");
        assert_eq!(compiled_key(order_before), compiled_key(order_after));
        let money = |bytes: &[u8]| {
            inputs(bytes).into_iter().find(|input| input.path == b"app/Money.sharp").map(|input| input.hash)
        };
        assert_ne!(money(order_before), money(order_after));
        assert_eq!(money(order_after), Some(source_hash(MONEY.replace("return 1;", "return 2;").as_bytes())));
    }

    #[test]
    fn an_inherited_member_is_read_from_the_class_that_declares_it() {
        let reader = "namespace App;\n\npublic class Reader\n{\n    public int read(Cash cash)\n    {\n        return cash.amount();\n    }\n}\n";
        let files = |money: &str| {
            let mut files = shop(money, RATE);
            files.push(("app/Reader.sharp", reader.to_string()));
            files
        };
        let before = shop_project(&files(MONEY));
        let after = shop_project(&files(&MONEY.replace("int amount()", "int amount(int scale = 1)")));

        let before = compile(&mut analyzed(&before), empty_stamp);
        let after = compile(&mut analyzed(&after), empty_stamp);

        assert!(input_paths(accepted(&before, "app/Reader.sharp")).contains(&"app/Money.sharp".to_string()));
        assert_ne!(
            compiled_key(accepted(&before, "app/Reader.sharp")),
            compiled_key(accepted(&after, "app/Reader.sharp"))
        );
    }

    const TEXT: &str = "namespace Sharp;\n\nextern global.ucfirst uses none;\n\npublic class Text\n{\n    public static string capitalized(string text) => global.ucfirst(text);\n}\n";
    const TITLE: &str = "namespace App;\n\nimport Sharp.Text;\n\npublic class Title\n{\n    public string of(string name)\n    {\n        return Text.capitalized(name);\n    }\n}\n";
    const TEXT_PATH: &str = "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp";

    #[test]
    fn a_caller_inlines_the_library_form_and_a_library_body_edit_changes_its_key() {
        let before = project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)]);
        let lowered = TEXT.replace("ucfirst", "lcfirst");
        let after = project(&[(TEXT_PATH, lowered.as_str()), ("app/Title.sharp", TITLE)]);

        let before = compile(&mut analyzed(&before), empty_stamp);
        let after = compile(&mut analyzed(&after), empty_stamp);

        let title = accepted(&before, "app/Title.sharp");
        assert!(title.windows(b"ucfirst".len()).any(|window| window == b"ucfirst"), "the form is inlined");
        accepted(&before, TEXT_PATH);
        assert_ne!(compiled_key(title), compiled_key(accepted(&after, "app/Title.sharp")));
    }

    /// Decision 13: the standard library's forms come from the library files `compile` lowers and accepts, so neither a
    /// library file it refuses for an error nor one the database holds as a package's, which it doesn't lower, gives
    /// one.
    #[test]
    fn the_library_forms_come_only_from_the_library_files_the_compile_accepts() {
        let words = "namespace Sharp;\n\npublic class Words\n{\n    public static string loud(string text) => global.ucfirst(text);\n\n    public int wrong() => \"one\";\n}\n";
        let quiet = "namespace Sharp;\n\npublic class Quiet\n{\n    public static string low(string text) => global.lcfirst(text);\n}\n";
        let mut database = project(&[
            (TEXT_PATH, TEXT),
            ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Words.sharp", words),
        ]);
        let name = "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Quiet.sharp";
        let mut packaged = File::new(
            Cow::Borrowed(name.as_bytes()),
            FileType::Vendored,
            Some(Path::new("/project").join(name)),
            Cow::Borrowed(quiet.as_bytes()),
        );
        packaged.is_standard_library = true;
        database.add(packaged);
        let mut service = analyzed(&database);

        let forms = service.standard_library_forms(|issues| issues).expect("the library lowers");
        let compiled = compile(&mut service, empty_stamp);

        let members: Vec<String> = forms
            .iter()
            .map(|(class, member, _)| {
                format!("{}::{}", String::from_utf8_lossy(class), String::from_utf8_lossy(member))
            })
            .collect();
        assert_eq!(members, ["Sharp\\Text::capitalized"]);
        assert!(matches!(
            compiled["vendor/heyjordanparker/php-sharp-composer/library/Sharp/Words.sharp"],
            Compilation::Refused(_)
        ));
        assert!(!compiled.contains_key(name));
    }

    /// Two compiles of the same library sources write the same codex bytes, as two runs of `mago compile` must, so a
    /// release's codex depends on its sources alone. Each map a compile builds in this one process draws its own seed
    /// where a map's order follows one.
    #[test]
    fn two_compiles_of_the_same_library_write_the_same_codex() {
        let library: Vec<(String, String)> = (0..12)
            .map(|index| {
                (
                    format!("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part{index}.sharp"),
                    format!("namespace Sharp;\n\npublic class Part{index}\n{{\n    public static int value() => {index};\n}}\n"),
                )
            })
            .collect();
        let files: Vec<(&str, &str)> = library.iter().map(|(name, code)| (name.as_str(), code.as_str())).collect();
        let codex = || {
            let mut service = analyzed(&project(&files));
            let codex = service.library_codex(|issues| issues).expect("the library compiles");

            codex.encode("1.2.3", [0; 16]).expect("the codex encodes")
        };

        assert_eq!(codex(), codex());
    }

    /// A compile of the library after an edit writes the codex a compile of the edited library from scratch writes, so
    /// a library file added since the last compile is in it with every other.
    #[test]
    fn an_incremental_compile_of_the_library_writes_the_codex_a_compile_from_scratch_writes() {
        let library: Vec<(String, String)> = (0..13)
            .map(|index| {
                (
                    format!("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part{index}.sharp"),
                    format!("namespace Sharp;\n\npublic class Part{index}\n{{\n    public static int value() => {index};\n}}\n"),
                )
            })
            .collect();
        let files: Vec<(&str, &str)> = library.iter().map(|(name, code)| (name.as_str(), code.as_str())).collect();
        let edited = project(&files);
        let mut service = analyzed(&project(&files[..12]));
        service.update_database(edited.read_only());
        service.analyze_incremental(None).expect("the edit analyzes");
        let codex = |service: &mut IncrementalAnalysisService| {
            let codex = service.library_codex(|issues| issues).expect("the library compiles");

            codex.encode("1.2.3", [0; 16]).expect("the codex encodes")
        };

        assert_eq!(codex(&mut service), codex(&mut analyzed(&edited)));
    }

    /// A library file whose lowering panics fails the library's forms with the internal compiler error, where its forms
    /// would leave unseen. Its errors refuse nothing here, as the hosts' compile's don't, and an `emit` in a project with
    /// no dispatcher, which only a project without the standard library is, is code the bridge doesn't survive.
    #[test]
    fn a_library_file_whose_lowering_panics_fails_the_library_forms_with_the_internal_compiler_error() {
        let menu = "namespace Sharp;\n\npublic class Menu\n{\n    public static void names()\n    {\n        emit new Menu();\n    }\n}\n";
        let database =
            project(&[(TEXT_PATH, TEXT), ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Menu.sharp", menu)]);
        let mut service = analyzed(&database);

        let Err(OrchestratorError::General(message)) = service.standard_library_forms(|_| IssueCollection::default())
        else {
            panic!("the library's forms ignore the panic");
        };

        assert_eq!(
            message,
            "Internal compiler error: the lowering of vendor/heyjordanparker/php-sharp-composer/library/Sharp/Menu.sharp panicked: internal error: entered unreachable code: the checker refuses an `emit` in a project without a dispatcher"
        );
    }

    /// A function several polyfill files declare, each its own way, is read as the declaration the codebase keeps,
    /// never as the one its map of files happens to list last. So every compile of one tree gives the PHP# file that
    /// calls it one key, whichever order the process walks the files in.
    #[test]
    fn a_function_several_files_declare_is_read_in_its_caller_key_as_the_declaration_the_codebase_keeps() {
        let text = TEXT.replace("ucfirst", "shout");
        let polyfills: Vec<(String, String)> = ["string", "?string", "int|string", "float|string", "bool|string"]
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                (
                    format!("vendor/acme/polyfill/bootstrap{index}.php"),
                    format!("<?php\n\nif (!\\function_exists('shout')) {{\n    function shout({parameter} $text): string\n    {{\n        return (string) $text;\n    }}\n}}\n"),
                )
            })
            .collect();
        let key = |polyfills: &[(String, String)]| {
            let mut files: Vec<(&str, &str)> =
                polyfills.iter().map(|(name, code)| (name.as_str(), code.as_str())).collect();
            files.push((TEXT_PATH, text.as_str()));
            let mut service = analyzed(&project(&files));
            let kept =
                service.codebase.get_function(word("shout")).expect("the codebase keeps one `shout`").span.file_id;

            (kept, compiled_key(accepted(&compile(&mut service, empty_stamp), TEXT_PATH)))
        };

        let (kept, every) = key(&polyfills);
        let kept = polyfills.iter().find(|(name, _)| FileId::new(name.as_bytes()) == kept).expect("a polyfill is kept");
        let (_, alone) = key(std::slice::from_ref(kept));

        assert_eq!(every, alone, "the caller reads `shout` as {}", kept.0);
    }

    /// Spec section 21: a lambda's function type lists the effects of each body it calls, in any file, so the file
    /// of each body a call reaches is an input, along every chain of calls. An edit two calls away that gives or takes
    /// an effect changes the lambda's type text and its key on a warm compile, as on a clean one. An edit that keeps
    /// the effects keeps the key.
    #[test]
    fn a_body_edit_two_calls_away_that_changes_its_effects_changes_the_callers_function_type() {
        let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
        let clerk = "namespace App;\n\npublic class Clerk\n{\n    public int count(Meter meter) => new Ledger().tally(meter);\n}\n";
        let ledger = |tally: &str| {
            format!("namespace App;\n\npublic class Ledger\n{{\n    public int tally(Meter meter) => {tally};\n}}\n")
        };
        // Desk names neither `Ledger` nor its method, so only the effects reach its file from there.
        let desk = "namespace App;\n\npublic class Desk\n{\n    public Any? counter(Clerk clerk, Meter meter) => () => clerk.count(meter);\n}\n";
        let files = |tally: &str| {
            let ledger = ledger(tally);

            project(&[
                ("app/Meter.sharp", meter),
                ("app/Clerk.sharp", clerk),
                ("app/Ledger.sharp", ledger.as_str()),
                ("app/Desk.sharp", desk),
            ])
        };
        let spells = |bytes: &[u8], text: &[u8]| bytes.windows(text.len()).any(|window| window == text);

        let (pure, kept, metered) = (files("1"), files("2"), files("meter.now()"));
        for (before, after, text) in
            [(&pure, &metered, b"Function<int() uses App.Meter>".as_slice()), (&metered, &pure, b"Function<int()>")]
        {
            let mut warm = analyzed(before);
            let before_compiled = compile(&mut warm, empty_stamp);
            warm.update_database(after.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm_compiled = compile(&mut warm, empty_stamp);
            let clean_compiled = compile(&mut analyzed(after), empty_stamp);

            let desk = accepted(&warm_compiled, "app/Desk.sharp");
            assert!(input_paths(desk).contains(&"app/Ledger.sharp".to_string()), "{:?}", input_paths(desk));
            assert!(spells(desk, text), "{}", String::from_utf8_lossy(text));
            assert_ne!(compiled_key(accepted(&before_compiled, "app/Desk.sharp")), compiled_key(desk));
            assert_eq!(bodies(&warm_compiled), bodies(&clean_compiled));
        }

        let pure = compile(&mut analyzed(&pure), empty_stamp);
        let kept = compile(&mut analyzed(&kept), empty_stamp);
        assert_eq!(
            compiled_key(accepted(&pure, "app/Desk.sharp")),
            compiled_key(accepted(&kept, "app/Desk.sharp")),
            "an edit that keeps the effects keeps the key"
        );
    }

    /// Spec section 6.1: a getter reaches no effect. An edit that gives one an effect, after an earlier compile of the
    /// same service, refuses the getter's file with the error and compiles what a clean compile of the edit compiles,
    /// and the edit's analysis and its compile solve the project's effects once between them.
    #[test]
    fn an_edit_that_gives_a_getter_an_effect_refuses_it_as_a_clean_compile_does_solving_the_effects_once() {
        let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
        let order = "namespace App;\n\npublic class Order\n{\n    public int price(Meter meter) => meter.now();\n}\n";
        let files = |total: &str| {
            let cart = format!(
                "namespace App;\n\npublic class Cart\n{{\n    public Cart(private Order order, private Meter meter) {{ }}\n\n    public int total => {total};\n}}\n"
            );

            project(&[("app/Meter.sharp", meter), ("app/Order.sharp", order), ("app/Cart.sharp", cart.as_str())])
        };
        let (quiet, metered) = (files("1"), files("this.order.price(this.meter)"));

        let mut warm = analyzed(&quiet);
        let quiet_compiled = compile(&mut warm, empty_stamp);
        assert!(matches!(quiet_compiled.get("app/Cart.sharp"), Some(Compilation::Accepted(_))), "{quiet_compiled:?}");
        warm.update_database(metered.read_only());
        let before_edit = warm.solves.load(std::sync::atomic::Ordering::Relaxed);
        warm.analyze_incremental(None).expect("the warm path runs");
        let warm_compiled = compile(&mut warm, empty_stamp);
        let solves = warm.solves.load(std::sync::atomic::Ordering::Relaxed) - before_edit;

        let Some(Compilation::Refused(errors)) = warm_compiled.get("app/Cart.sharp") else {
            panic!("the getter's file is refused: {warm_compiled:?}");
        };
        assert_eq!(
            messages(errors),
            [
                "`Cart.total`'s `get` reaches `Order.price`, which calls `Meter.now` with the effect `Meter`, and a property's read has no effects."
            ]
        );
        assert_eq!(bodies(&warm_compiled), bodies(&compile(&mut analyzed(&metered), empty_stamp)));
        assert_eq!(solves, 1, "the edit's analysis and compile solve the effects once");
    }

    /// The service a later run restores from the analysis `first` stored in `objects`, over `database`, the project as
    /// that run finds it.
    fn restored(
        first: &IncrementalAnalysisService,
        objects: &mago_objects::Objects,
        database: &Database<'static>,
    ) -> IncrementalAnalysisService {
        let root = first.persist(b"key", 0, objects).expect("the state is stored").expect("the service holds state");
        let mut restored = IncrementalAnalysisService::new(
            database.read_only(),
            prelude,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        );
        let folders = mago_database::membership::CanonicalFolders::default();
        assert!(restored.restore(objects, root, b"key", None, &folders).expect("the restore runs"));

        restored
    }

    /// A metered project: `app/Cart.sharp`'s getter `total` reads `this.order.price(this.meter)` when `metered`, and `1`
    /// otherwise, where `Order.price` calls `Meter.now`, a member of an effect class.
    fn metered_project(metered: bool, order: &str) -> Database<'static> {
        let total = if metered { "this.order.price(this.meter)" } else { "1" };
        let cart = format!(
            "namespace App;\n\npublic class Cart\n{{\n    public Cart(private Order order, private Meter meter) {{ }}\n\n    public int total => {total};\n}}\n"
        );

        project(&[("app/Meter.sharp", METER), ("app/Order.sharp", order), ("app/Cart.sharp", cart.as_str())])
    }

    const METER: &str = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";

    const METERED_ORDER: &str =
        "namespace App;\n\npublic class Order\n{\n    public int price(Meter meter) => meter.now();\n}\n";

    /// A body edit in a later run, a newline after `app/Order.sharp`'s class, keeps every file's effect summaries, so
    /// that run neither solves the project's effects nor reads a file's summaries: it reads the solve the last run
    /// stored, and compiles what a clean compile of the edit compiles.
    #[test]
    fn a_body_edit_that_keeps_every_effect_summary_solves_no_effects_and_decodes_no_summary() {
        let base = metered_project(false, METERED_ORDER);
        let edited = metered_project(false, &format!("{METERED_ORDER}\n"));
        let mut first = analyzed(&base);
        compile(&mut first, empty_stamp);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let compiled = compile(&mut later, empty_stamp);

        let read = |counter: &std::sync::atomic::AtomicUsize| counter.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!((read(&later.solves), read(&later.summaries_read)), (0, 0), "solves, then summaries read");
        assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
    }

    /// Spec section 6.1: an edit in a later run that gives a getter an effect changes its file's effect summaries, so
    /// that run solves the effects again and refuses the getter as a clean compile of the edit does.
    #[test]
    fn an_edit_that_changes_an_effect_summary_solves_again_and_matches_a_clean_compile() {
        let base = metered_project(false, METERED_ORDER);
        let edited = metered_project(true, METERED_ORDER);
        let mut first = analyzed(&base);
        compile(&mut first, empty_stamp);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let compiled = compile(&mut later, empty_stamp);

        let Some(Compilation::Refused(errors)) = compiled.get("app/Cart.sharp") else {
            panic!("the getter's file is refused: {compiled:?}");
        };
        assert_eq!(
            messages(errors),
            [
                "`Cart.total`'s `get` reaches `Order.price`, which calls `Meter.now` with the effect `Meter`, and a property's read has no effects."
            ]
        );
        assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
    }

    const PARENT: &str =
        "namespace App;\n\npublic abstract class PARENT\n{\n    public virtual int price(Meter meter) => 1;\n}\n";

    /// Spec section 6.1: an edit in a later run that gives `Sale` a new parent, `Basic` in place of `Plain`, keeps every
    /// file's effect summaries, since the two names are as long, but makes `Sale.price` an override of the `Basic.price`
    /// that the getter `Cart.total` calls. The solve reads the classes' parents, so that run solves again and refuses
    /// the getter as a clean compile of the edit does.
    #[test]
    fn an_edit_that_changes_a_class_s_parent_and_keeps_every_summary_solves_again() {
        let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Basic item, private Meter meter) { }\n\n    public int total => this.item.price(this.meter);\n}\n";
        let files = |sale_parent: &str| {
            let sale = format!(
                "namespace App;\n\npublic class Sale : {sale_parent}\n{{\n    public override int price(Meter meter) => meter.now();\n}}\n"
            );
            let (basic, plain) = (PARENT.replace("PARENT", "Basic"), PARENT.replace("PARENT", "Plain"));

            project(&[
                ("app/Meter.sharp", METER),
                ("app/Basic.sharp", basic.as_str()),
                ("app/Plain.sharp", plain.as_str()),
                ("app/Sale.sharp", sale.as_str()),
                ("app/Cart.sharp", cart),
            ])
        };
        let (base, edited) = (files("Plain"), files("Basic"));
        let mut first = analyzed(&base);
        let before = compile(&mut first, empty_stamp);
        assert!(matches!(before.get("app/Cart.sharp"), Some(Compilation::Accepted(_))), "{before:?}");
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let compiled = compile(&mut later, empty_stamp);

        let Some(Compilation::Refused(errors)) = compiled.get("app/Cart.sharp") else {
            panic!("the getter's file is refused: {compiled:?}");
        };
        assert_eq!(
            messages(errors),
            [
                "`Cart.total`'s `get` reaches `Sale.price`, which calls `Meter.now` with the effect `Meter`, and a property's read has no effects."
            ]
        );
        assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
    }

    /// A lawful project whose `Money.kept` runs `kept`, and whose `Digits` states a law of its own.
    fn reaching_project(kept: &str) -> Database<'static> {
        let money = format!(
            "namespace App.Shared;\n\npublic class Money\n{{\n    public static int kept(int a) => {kept};\n\n    law keeps(int a) => Money.kept(a) == a;\n}}\n"
        );

        project(&[
            ("app/Shared/Money.sharp", money.as_str()),
            (
                "app/Shared/Digits.sharp",
                "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n\n    law keepsAll(int a) => Digits.keep(a) == a;\n}\n",
            ),
        ])
    }

    /// The files the laws of `app/Shared/Money.sharp` reach, by their names, as the compile of `service` gave its law
    /// check.
    fn money_law_reach(service: &mut IncrementalAnalysisService) -> Vec<String> {
        let money = FileId::new(b"app/Shared/Money.sharp");
        let mut reached = Vec::new();
        fresh(
            service,
            empty_stamp,
            |_, reach, _| {
                reached = reach.files(money).to_vec();
                Ok(HashMap::default())
            },
            &Library::default(),
            |issues| issues,
        )
        .expect("the compile runs");
        let database = service.database();
        let mut names: Vec<String> = reached
            .iter()
            .map(|file_id| String::from_utf8_lossy(&database.get(file_id).expect("a reached file exists").name).into())
            .collect();
        names.sort_unstable();

        names
    }

    /// A body edit in a later run, a newline after `app/Shared/Money.sharp`'s class, changes no declaration and no
    /// reference edge, so that run's compile reads the law reach the last run stored, and walks no law's reach.
    #[test]
    fn a_body_edit_that_adds_no_reference_edge_reads_the_stored_law_reach() {
        let base = reaching_project("a");
        let edited = project(&[
            (
                "app/Shared/Money.sharp",
                "namespace App.Shared;\n\npublic class Money\n{\n    public static int kept(int a) => a;\n\n    law keeps(int a) => Money.kept(a) == a;\n}\n\n",
            ),
            (
                "app/Shared/Digits.sharp",
                "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n\n    law keepsAll(int a) => Digits.keep(a) == a;\n}\n",
            ),
        ]);
        let mut first = analyzed(&base);
        compile(&mut first, empty_stamp);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let reached = money_law_reach(&mut later);

        assert_eq!(later.reach_walks.load(std::sync::atomic::Ordering::Relaxed), 0, "the compile walked the reach");
        assert_eq!(reached, money_law_reach(&mut analyzed(&edited)));
    }

    /// A body edit in a later run, a newline after `app/Order.sharp`'s class, which `app/Cart.sharp`'s getter calls,
    /// changes no declaration and no reference edge, so that run's compile reads the cascade walk the last run stored,
    /// walks no cascade edge, and compiles what a clean compile of the edit compiles.
    #[test]
    fn a_body_edit_that_adds_no_reference_edge_reads_the_stored_cascade_walk() {
        let base = metered_project(true, METERED_ORDER);
        let edited = metered_project(true, &format!("{METERED_ORDER}\n"));
        let mut first = analyzed(&base);
        compile(&mut first, empty_stamp);
        assert_eq!(first.cascade_walks.load(std::sync::atomic::Ordering::Relaxed), 1, "the first compile's walks");
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let compiled = compile(&mut later, empty_stamp);

        assert_eq!(later.cascade_walks.load(std::sync::atomic::Ordering::Relaxed), 0, "the compile walked the cascade");
        assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
    }

    /// A body edit in a later run names the codebase's declarations once in its recheck, once in its compile and once
    /// in its persist, and every query of the pass or the persist reads that name.
    #[test]
    fn an_edit_names_its_declarations_once_per_persist_and_once_per_pass() {
        let base = metered_project(true, METERED_ORDER);
        let edited = metered_project(true, &format!("{METERED_ORDER}\n"));
        let mut first = analyzed(&base);
        compile(&mut first, empty_stamp);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());
        let mut later = restored(&first, &objects, &edited);
        let named = |service: &IncrementalAnalysisService| {
            service.declarations_names.swap(0, std::sync::atomic::Ordering::Relaxed)
        };
        named(&later);

        later.analyze_incremental(None).expect("the recheck runs");
        let rechecked = named(&later);
        compile(&mut later, empty_stamp);
        let compiled = named(&later);
        later.persist(b"key", 0, &objects).expect("the state is stored");
        let persisted = named(&later);

        assert_eq!((rechecked, compiled, persisted), (1, 1, 1), "the recheck's, the compile's and the persist's names");
    }

    /// A body edit in a later run that adds a call of `Digits.keep`, whose class states a law, to `Money.kept`, which
    /// `Money`'s law runs, adds a reference edge, so `Money`'s law reaches `Digits` as a clean compile's does.
    #[test]
    fn a_body_edit_that_adds_a_call_reaches_the_new_callee_s_laws() {
        let base = reaching_project("a");
        let edited = reaching_project("Digits.keep(a)");
        let mut first = analyzed(&base);
        assert_eq!(money_law_reach(&mut first), ["app/Shared/Money.sharp"]);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let reached = money_law_reach(&mut later);

        assert_eq!(reached, ["app/Shared/Digits.sharp", "app/Shared/Money.sharp"]);
        assert_eq!(reached, money_law_reach(&mut analyzed(&edited)));
    }

    /// A project, as its composer.json marks its files, whose `app/Shop/Cart.sharp` is `cart` and whose `Cart.total`,
    /// which nothing uses, is too wide.
    fn wide_project(cart: &str) -> Database<'static> {
        let mut database =
            Database::new(DatabaseConfiguration::new(Path::new("/project"), vec![], vec![], vec![], vec![]));
        let mut file = File::new(
            Cow::Borrowed(b"app/Shop/Cart.sharp"),
            FileType::Host,
            Some(Path::new("/project").join("app/Shop/Cart.sharp")),
            Cow::Owned(cart.as_bytes().to_vec()),
        );
        file.is_project = true;
        database.add(file);

        database
    }

    /// `app/Shop/Cart.sharp` before a later run's edit.
    const CART: &str = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n";

    /// The too-wide errors the analysis `service` holds, each by its message and the line its member's name is on.
    fn too_wide_lines(service: &IncrementalAnalysisService) -> Vec<(String, u32)> {
        service
            .collect_all_issues()
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
            .map(|issue| {
                let span = issue.primary_span().expect("a too-wide error names its member");
                let file = service.database().get(&span.file_id).expect("the member's file exists");

                (issue.message.clone(), file.line_number(span.start.offset) + 1)
            })
            .collect()
    }

    /// The too-wide errors of `Cart` on line `cart` and of `Cart.total` on line `total`, which nothing uses.
    fn too_wide_at(cart: u32, total: u32) -> Vec<(String, u32)> {
        vec![
            ("`Cart` is public, and nothing outside `App.Shop` uses it.".to_owned(), cart),
            ("`Cart.total` is public, and nothing outside `Cart` uses it.".to_owned(), total),
        ]
    }

    /// A body edit in a later run, `Cart.total` returning 2, changes no declaration and no reference edge, so that
    /// run's project-wide pass reads the too-wide and unused-class findings the last run stored, and looks for none.
    #[test]
    fn a_body_edit_that_adds_no_reference_edge_reads_the_stored_too_wide_findings() {
        let base = wide_project(CART);
        let edited = wide_project(&CART.replace("=> 1", "=> 2"));
        let first = analyzed(&base);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");

        assert_eq!(later.use_checks.load(std::sync::atomic::Ordering::Relaxed), 0, "the pass looked for the findings");
        assert_eq!(too_wide_lines(&later), too_wide_at(3, 5));
        assert_eq!(too_wide_lines(&later), too_wide_lines(&analyzed(&edited)));
    }

    /// A comment line a later run adds above `Cart`'s class moves `Cart.total` a line down, and the too-wide error the
    /// stored findings give reports it on its new line, as a clean analysis does.
    #[test]
    fn a_body_edit_above_a_too_wide_member_reports_it_on_its_own_line() {
        let base = wide_project(CART);
        let edited = wide_project(&CART.replace("\n\npublic class", "\n\n// A cart of the shop.\npublic class"));
        let first = analyzed(&base);
        assert_eq!(too_wide_lines(&first), too_wide_at(3, 5));
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());

        let mut later = restored(&first, &objects, &edited);
        later.analyze_incremental(None).expect("the recheck runs");

        assert_eq!(too_wide_lines(&later), too_wide_at(4, 6));
        assert_eq!(too_wide_lines(&later), too_wide_lines(&analyzed(&edited)));
    }

    /// One edit to the shop project, and the files the edit truly reaches.
    struct Edit {
        name: &'static str,
        edited: &'static str,
        money: String,
        rate: String,
        deleted: bool,
        reaches: &'static [&'static str],
    }

    fn edits() -> Vec<Edit> {
        let edit = |name, edited, money: String, rate: &str, reaches| Edit {
            name,
            edited,
            money,
            rate: rate.to_string(),
            deleted: false,
            reaches,
        };

        vec![
            edit("a body edit", "app/Money.sharp", MONEY.replace("return 1;", "return 2;"), RATE, &[]),
            edit("a blank line", "app/Money.sharp", MONEY.replace("{\n    public", "{\n\n    public"), RATE, &[]),
            edit(
                "a moved member",
                "app/Money.sharp",
                "namespace App;\n\npublic class Money\n{\n    public int amount()\n    {\n        return 1;\n    }\n\n    public const int CENTS = 100;\n}\n".to_string(),
                RATE,
                &[],
            ),
            edit(
                "a signature change with a descendant",
                "app/Money.sharp",
                MONEY.replace("int amount()", "int amount(int scale = 1)"),
                RATE,
                &["app/Cash.sharp", "app/Order.sharp"],
            ),
            edit(
                "a parent gaining a method",
                "app/Money.sharp",
                MONEY.replace("    public int amount()", "    public int fee()\n    {\n        return 0;\n    }\n\n    public int amount()"),
                RATE,
                &["app/Cash.sharp"],
            ),
            edit("a constant change", "app/Money.sharp", MONEY.replace("= 100", "= 1000"), RATE, &["app/Rates.sharp"]),
            edit(
                "a PHP dependency's signature change",
                "lib/Rate.php",
                MONEY.to_string(),
                &RATE.replace("percent(): int", "percent(int $scale = 1): int"),
                &["app/Order.sharp"],
            ),
            Edit {
                name: "a removed class",
                edited: "app/Money.sharp",
                money: MONEY.to_string(),
                rate: RATE.to_string(),
                deleted: true,
                reaches: &["app/Cash.sharp", "app/Order.sharp", "app/Rates.sharp"],
            },
        ]
    }

    #[test]
    fn the_files_whose_inputs_name_an_edited_file_hold_every_file_the_edit_reaches_and_the_warm_path_rechecks() {
        let base = shop_project(&shop(MONEY, RATE));
        let mut service = analyzed(&base);
        let compiled = compile(&mut service, empty_stamp);

        for edit in edits() {
            let naming: HashSet<&str> = compiled
                .iter()
                .filter(|(_, compilation)| {
                    matches!(compilation, Compilation::Accepted(bytes) if input_paths(bytes).iter().any(|path| path == edit.edited))
                })
                .map(|(name, _)| name.as_str())
                .collect();

            let mut files = shop(&edit.money, &edit.rate);
            if edit.deleted {
                files.retain(|(name, _)| *name != edit.edited);
            }
            let edited = shop_project(&files);

            let mut fresh = analyzed(&edited);
            let fresh_compiled = compile(&mut fresh, empty_stamp);
            let changed = |name: &str| match (compiled.get(name), fresh_compiled.get(name)) {
                (Some(Compilation::Refused(before)), Some(Compilation::Refused(after))) => {
                    messages(before) != messages(after)
                }
                (Some(Compilation::Accepted(before)), Some(Compilation::Accepted(after))) => {
                    compiled_key(before) != compiled_key(after)
                }
                (_, None) => false,
                _ => true,
            };
            let changed = compiled.keys().map(String::as_str).filter(|name| *name != edit.edited && changed(name));
            for reached in edit.reaches.iter().copied().chain(changed) {
                assert!(naming.contains(reached), "{}: {reached} does not name {}: {naming:?}", edit.name, edit.edited);
            }

            // Deleting a file removes the class it declares, and the warm path then runs a full analysis, which
            // rechecks every file.
            if edit.deleted {
                continue;
            }

            let mut warm = analyzed(&base);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let database = warm.database();
            for file_id in &warm.analyzed_files {
                let name =
                    String::from_utf8_lossy(&database.get(file_id).expect("an analyzed file exists").name).into_owned();
                if name != edit.edited && Path::new(&name).extension().is_some_and(|extension| extension == "sharp") {
                    assert!(
                        naming.contains(name.as_str()),
                        "{}: the warm path rechecks {name}, which does not name {}",
                        edit.name,
                        edit.edited
                    );
                }
            }
        }
    }

    /// Each edit compiles the same after the warm path as after a full analysis, in a one-off compile and under
    /// `mago analyze --watch`, which analyzes with `diff`. A body edit leaves every other class unanalyzed, and the
    /// compile still types each of their expressions.
    #[test]
    fn a_compile_after_each_edit_matches_a_clean_compile() {
        let base = shop_project(&shop(MONEY, RATE));

        for diff in [false, true] {
            for edit in edits() {
                let mut files = shop(&edit.money, &edit.rate);
                if edit.deleted {
                    files.retain(|(name, _)| *name != edit.edited);
                }
                let edited = shop_project(&files);

                let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                compile(&mut warm, empty_stamp);
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                let warm_compiled = compile(&mut warm, empty_stamp);
                let clean_compiled = compile(&mut analyzed(&edited), empty_stamp);

                assert_eq!(bodies(&warm_compiled), bodies(&clean_compiled), "diff {diff}: {}", edit.name);
            }
        }
    }

    /// A compile after a full analysis that kept what it gave the lowering of each PHP# file lowers each file from it,
    /// analyzing none again, and writes the bytes and refuses the files a compile that analyzes each file again does.
    #[test]
    fn a_compile_lowers_each_file_from_the_analysis_before_it_as_analyzing_the_file_again_lowers_it() {
        let generated = generated_project(40, 11);
        let fixtures = [
            shop_project(&shop(MONEY, RATE)),
            shop_project(&headers()),
            shop_project(&bounds()),
            shop_project(&constants()),
            project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)]),
            project(&generated.iter().map(|(name, contents)| (name.as_str(), contents.as_str())).collect::<Vec<_>>()),
        ];

        for database in &fixtures {
            let mut from_analysis = analyzed_for_lowering(database);
            let mut analyzing_again = analyzed(database);
            let lowered = compile(&mut from_analysis, empty_stamp);
            let lowered_again = compile(&mut analyzing_again, empty_stamp);

            assert_eq!(whole(&lowered), whole(&lowered_again));
            assert_eq!(analyzed_to_lower(&from_analysis), BTreeSet::new());
            assert_eq!(
                analyzed_to_lower(&analyzing_again),
                lowered
                    .iter()
                    .filter(|(_, compilation)| matches!(compilation, Compilation::Accepted(_)))
                    .map(|(name, _)| name.clone())
                    .collect::<BTreeSet<_>>()
            );
        }
    }

    /// An incremental analysis keeps nothing for the lowering, since it skips the methods it keeps, so the compile
    /// after it analyzes each file it lowers again, and writes what a clean compile writes.
    #[test]
    fn a_compile_after_an_incremental_analysis_analyzes_each_file_it_lowers_again() {
        let edited = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));
        let mut warm = analyzed_for_lowering(&shop_project(&shop(MONEY, RATE)));
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        let warm_compiled = compile(&mut warm, empty_stamp);

        assert_eq!(
            analyzed_to_lower(&warm),
            BTreeSet::from(
                [
                    "app/Cash.sharp",
                    "app/Money.sharp",
                    "app/Order.sharp",
                    "app/Rates.sharp",
                    "app/Stubs/Shop.sharp",
                    "app/Unrelated.sharp",
                ]
                .map(str::to_owned)
            )
        );
        assert_eq!(whole(&warm_compiled), whole(&compile(&mut analyzed_for_lowering(&edited), empty_stamp)));
    }

    /// The compiled files and the [`CompiledFiles`] of a compile of `service` that keeps each file `last` and
    /// `previous`, the compiled files of the last compile by name, hold whose key holds, and the name of each file whose
    /// compiled file it read. `intact` tells it which compiled files are the ones `previous` holds.
    fn compile_keeping(
        service: &mut IncrementalAnalysisService,
        last: CompiledFiles,
        previous: &BTreeMap<String, Compilation>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        intact: impl FnMut(&File) -> bool,
    ) -> (BTreeMap<String, Compilation>, CompiledFiles, BTreeSet<String>) {
        compile_keeping_checked(service, last, previous, stamp, intact, proved)
    }

    /// What [`compile_keeping`] gives, with `check` checking the laws.
    fn compile_keeping_checked(
        service: &mut IncrementalAnalysisService,
        last: CompiledFiles,
        previous: &BTreeMap<String, Compilation>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        mut intact: impl FnMut(&File) -> bool,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
    ) -> (BTreeMap<String, Compilation>, CompiledFiles, BTreeSet<String>) {
        let asked = std::sync::Mutex::new(BTreeSet::new());
        let compiled = |file: &File| {
            let name = String::from_utf8_lossy(&file.name).into_owned();
            let bytes = match previous.get(&name) {
                Some(Compilation::Accepted(bytes)) => Some(bytes.clone()),
                _ => None,
            };
            asked.lock().unwrap().insert(name);
            Ok(bytes)
        };
        let folder = Folder { last, compiled: &compiled, intact: &mut intact, write: &unwritten };
        let ((compiled, kept), _) = service
            .compile(folder, None, stamp, check, &Library::default(), |issues| issues)
            .expect("the compile runs");
        let database = service.database();
        let compiled = compiled
            .into_iter()
            .map(|(file_id, compilation)| {
                (
                    String::from_utf8_lossy(&database.get(&file_id).expect("a compiled file exists").name).into_owned(),
                    compilation,
                )
            })
            .collect();

        (compiled, kept, asked.into_inner().unwrap())
    }

    /// A compile after one that refused a file for its errors, and a law that reaches it, checks no law again and
    /// refuses both with the messages the last compile gave, while nothing changed, as a clean compile does.
    #[test]
    fn a_compile_after_no_change_checks_no_law_again_and_keeps_each_refusal() {
        let database = project(&[
            ("app/Bag.sharp", "namespace App;\n\npublic class Bag\n{\n    public int count() => \"one\";\n}\n"),
            (
                "app/Shelf.sharp",
                "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
            ),
            ("app/Order.sharp", ORDER),
        ]);
        let checked = std::cell::RefCell::new(Vec::new());
        let check = |translations: Vec<Arc<Translation>>, _: &Reach, errored: &HashSet<FileId>| {
            checked.borrow_mut().push(translations.len());
            Ok(refusals(&translations, errored))
        };
        let mut service = analyzed(&database);
        let (first, last, _) = compile_keeping_checked(
            &mut service,
            CompiledFiles::default(),
            &BTreeMap::new(),
            empty_stamp,
            |_| false,
            check,
        );
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        service.analyze_incremental(None).expect("the warm path runs");

        let (second, _, _) = compile_keeping_checked(&mut service, last, &first, empty_stamp, |_| false, check);

        let refused = |compiled: &BTreeMap<String, Compilation>| {
            ["app/Bag.sharp", "app/Shelf.sharp"].map(|name| match compiled.get(name) {
                Some(Compilation::Refused(issues)) => messages(issues),
                other => panic!("{name} is not refused: {other:?}"),
            })
        };
        assert_eq!(refused(&second), refused(&first));
        assert_eq!(checked.into_inner()[1], 0, "the second compile checks a law again");
    }

    /// A compile after an edit of a file no law reaches reads none of the standard library codex's translations, which
    /// only a law checked again takes, so it compiles and keeps each refusal from a codex whose translations are damaged,
    /// and a compile after an edit of a file a law reaches returns the damaged-codex error.
    #[test]
    fn a_compile_whose_edit_no_law_reaches_reads_no_codex_translation() {
        let files = |count: &str, extra: &str| {
            project(&[
                (
                    "app/Bag.sharp",
                    &format!("namespace App;\n\npublic class Bag\n{{\n    public int count() => {count};\n}}\n"),
                ),
                (
                    "app/Shelf.sharp",
                    "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
                ),
                ("app/Order.sharp", &ORDER.replace("extra + 1", extra)),
            ])
        };
        let check = |translations: Vec<Arc<Translation>>, _: &Reach, errored: &HashSet<FileId>| {
            Ok(refusals(&translations, errored))
        };
        let library = project(&[(
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part0.sharp",
            "namespace Sharp;\n\npublic class Part0\n{\n    public static int value() => 0;\n}\n",
        )]);
        let bytes = analyzed(&library)
            .library_codex(|issues| issues)
            .expect("the library compiles")
            .encode("1.2.3", [0; 16])
            .expect("the codex encodes");
        let codex = |bytes: &[u8]| Arc::new(LibraryCodex::decode(bytes, "1.2.3").expect("the codex decodes").0);
        let mut service = IncrementalAnalysisService::new(
            files("\"one\"", "extra + 1").read_only(),
            prelude,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        )
        .with_library(Some(codex(&bytes)));
        service.analyze().expect("the analysis runs");
        let (first, last, _) = compile_keeping_checked(
            &mut service,
            CompiledFiles::default(),
            &BTreeMap::new(),
            empty_stamp,
            |_| false,
            check,
        );
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        let mut service = service.with_library(Some(codex(&bytes[..bytes.len() - 3])));
        service.update_database(files("\"one\"", "extra + 2").read_only());
        service.analyze_incremental(None).expect("the warm path runs");

        let (second, last, _) = compile_keeping_checked(&mut service, last, &first, empty_stamp, |_| false, check);

        let refused = |compiled: &BTreeMap<String, Compilation>| {
            ["app/Bag.sharp", "app/Shelf.sharp"].map(|name| match compiled.get(name) {
                Some(Compilation::Refused(issues)) => messages(issues),
                other => panic!("{name} is not refused: {other:?}"),
            })
        };
        assert_eq!(refused(&second), refused(&first));
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        service.update_database(files("1", "extra + 2").read_only());
        service.analyze_incremental(None).expect("the warm path runs");
        let compiled = |_: &File| Ok::<Option<Vec<u8>>, DatabaseError>(None);
        let mut intact = |_: &File| false;
        let folder = Folder { last, compiled: &compiled, intact: &mut intact, write: &unwritten };

        let Err(OrchestratorError::General(message)) =
            service.compile(folder, None, empty_stamp, check, &Library::default(), |issues| issues)
        else {
            panic!("a compile after an edit a law reaches reads no translation of the damaged codex");
        };
        assert!(message.contains("codex is damaged"), "{message}");
    }

    /// A file's errors are the same refusal in any order, and not when one is missing or appears twice.
    #[test]
    fn a_refusal_for_errors_holds_while_the_analysis_reports_the_same_errors_in_any_order() {
        let collection =
            |messages: &[&str]| messages.iter().map(|message| Issue::error(*message)).collect::<IssueCollection>();

        assert!(same_issues(&collection(&["a", "b", "b"]), &collection(&["b", "a", "b"])));
        assert!(!same_issues(&collection(&["a", "b"]), &collection(&["a", "b", "b"])));
        assert!(!same_issues(&collection(&["a", "a"]), &collection(&["a", "b"])));
    }

    /// Once an edit fixes the file whose errors refused it and the law that reaches it, a compile after the one that
    /// refused both lowers the file and checks the law again, and gives what a clean compile of the edited files gives.
    #[test]
    fn a_compile_after_an_edit_that_fixes_a_refused_file_gives_what_a_clean_compile_gives() {
        let files = |count: &str| {
            project(&[
                (
                    "app/Bag.sharp",
                    &format!("namespace App;\n\npublic class Bag\n{{\n    public int count() => {count};\n}}\n"),
                ),
                (
                    "app/Shelf.sharp",
                    "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
                ),
                ("app/Order.sharp", ORDER),
            ])
        };
        let check = |translations: Vec<Arc<Translation>>, _: &Reach, errored: &HashSet<FileId>| {
            Ok(refusals(&translations, errored))
        };
        let edited = files("1");
        let mut service = analyzed(&files("\"one\""));
        let (first, last, _) = compile_keeping_checked(
            &mut service,
            CompiledFiles::default(),
            &BTreeMap::new(),
            empty_stamp,
            |_| false,
            check,
        );
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        service.update_database(edited.read_only());
        service.analyze_incremental(None).expect("the warm path runs");

        let (second, _, _) = compile_keeping_checked(&mut service, last, &first, empty_stamp, |_| false, check);

        let (clean, _, _) = compile_keeping_checked(
            &mut analyzed(&edited),
            CompiledFiles::default(),
            &BTreeMap::new(),
            empty_stamp,
            |_| false,
            check,
        );
        assert!(matches!(first.get("app/Shelf.sharp"), Some(Compilation::Refused(_))), "{first:?}");
        assert_eq!(standing(&second, &first), whole(&clean));
    }

    /// [`whole`] of `compiled`, where a kept file is the bytes of `previous` it stands as.
    fn standing<'compiled>(
        compiled: &'compiled BTreeMap<String, Compilation>,
        previous: &'compiled BTreeMap<String, Compilation>,
    ) -> BTreeMap<&'compiled str, Result<&'compiled [u8], Vec<String>>> {
        compiled
            .iter()
            .map(|(name, compilation)| {
                let outcome = match compilation {
                    Compilation::Accepted(bytes) => Ok(bytes.as_slice()),
                    Compilation::Refused(issues) => Err(messages(issues)),
                    Compilation::Kept => Ok(accepted(previous, name)),
                };
                (name.as_str(), outcome)
            })
            .collect()
    }

    /// Each compiled file's bytes, and each refused file's messages.
    fn whole(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<&str, Result<&[u8], Vec<String>>> {
        compiled
            .iter()
            .map(|(name, compilation)| {
                let outcome = match compilation {
                    Compilation::Accepted(bytes) => Ok(bytes.as_slice()),
                    Compilation::Refused(issues) => Err(messages(issues)),
                    Compilation::Kept => panic!("{name} was kept unread"),
                };
                (name.as_str(), outcome)
            })
            .collect()
    }

    /// After each edit, a compile that keeps the compiled file of each file whose key holds writes the bytes a clean
    /// compile of the edited project writes, and keeps exactly the files whose key the edit left as it was, so the
    /// edited file is lowered again and a file the edit doesn't reach is not.
    #[test]
    fn a_compile_that_keeps_each_file_whose_key_holds_matches_a_clean_compile_after_each_edit() {
        let base = shop_project(&shop(MONEY, RATE));

        for edit in edits().into_iter().filter(|edit| !edit.deleted) {
            let edited = shop_project(&shop(&edit.money, &edit.rate));
            let mut warm = analyzed(&base);
            let (before, last, _) =
                compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
            let last =
                CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");

            let (kept_compiled, _, kept) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);
            let clean = compile(&mut analyzed(&edited), empty_stamp);

            assert_eq!(standing(&kept_compiled, &before), whole(&clean), "{}", edit.name);
            let unchanged: BTreeSet<String> = before
                .iter()
                .filter(|(name, compilation)| match (compilation, clean.get(*name)) {
                    (Compilation::Accepted(before), Some(Compilation::Accepted(after))) => {
                        compiled_key(before) == compiled_key(after)
                    }
                    _ => false,
                })
                .map(|(name, _)| name.clone())
                .collect();
            assert_eq!(kept, unchanged, "{}", edit.name);
            assert!(!kept.contains(edit.edited), "{}", edit.name);
            assert!(kept.contains("app/Unrelated.sharp"), "{}", edit.name);
        }
    }

    /// A newline appended to one file changes no input any other file's key reads, so the compile after it computes
    /// the key of the edited file alone and keeps every other file with its recorded key.
    #[test]
    fn a_newline_edit_computes_the_key_of_the_edited_file_alone() {
        let base = shop_project(&shop(MONEY, RATE));
        let edited = shop_project(&shop(&format!("{MONEY}\n"), RATE));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        CURRENT_KEYS.with(|keys| keys.borrow_mut().clear());
        let (kept_compiled, _, _) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);
        let keys = CURRENT_KEYS.with(|keys| keys.borrow().len());

        assert_eq!(standing(&kept_compiled, &before), whole(&compile(&mut analyzed(&edited), empty_stamp)));
        assert_eq!(keys, 1, "the compile computes the key of the edited file alone");
    }

    /// The bytes of the record of `edited`'s compile after `base`'s, which keeps each file whose key holds, the bytes of the
    /// record of a clean compile of `edited`, each as the record is written and read back between compiles, and how many
    /// of the first record's files hold the bytes they were read from.
    fn records_after_an_edit(base: &Database<'static>, edited: &Database<'static>) -> (Vec<u8>, Vec<u8>, usize) {
        let mut warm = analyzed(base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(base), |_| false);
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (_, kept, _) = compile_keeping(&mut warm, last, &before, database_stamp(edited), |_| true);
        let (_, clean, _) = compile_keeping(
            &mut analyzed(edited),
            CompiledFiles::default(),
            &BTreeMap::new(),
            database_stamp(edited),
            |_| false,
        );

        (
            kept.encode(CHECKER, [0; 16]).expect("the record encodes"),
            clean.encode(CHECKER, [0; 16]).expect("the record encodes"),
            kept.files.values().filter(|stored| stored.bytes.is_some()).count(),
        )
    }

    /// A newline appended to one file keeps the bytes of every other file's entry, and the record the edit's compile writes
    /// is the one a clean compile of the edited tree writes.
    #[test]
    fn a_record_written_after_a_newline_edit_encodes_what_a_clean_compile_encodes() {
        let base = shop_project(&shop(MONEY, RATE));
        let edited = shop_project(&shop(&format!("{MONEY}\n"), RATE));

        let (kept, clean, reused) = records_after_an_edit(&base, &edited);

        assert!(kept == clean, "the record after the edit differs from the record of a clean compile");
        assert!(reused > 0, "{reused}");
    }

    /// A file whose path sorts before every recorded path, and which another file reads, moves the place of every path
    /// in the record, so no file keeps its bytes, and the record is the one a clean compile writes.
    #[test]
    fn a_record_written_after_a_file_whose_path_sorts_first_joins_encodes_what_a_clean_compile_encodes() {
        let rates = RATES.replace("Money.CENTS", "Money.CENTS + Aaa.ONE");
        let first = "namespace App;\n\npublic class Aaa\n{\n    public const int ONE = 1;\n}\n";
        let base = shop_project(&shop(MONEY, RATE));
        let mut files = shop(MONEY, RATE);
        files.iter_mut().find(|(name, _)| *name == "app/Rates.sharp").expect("the shop has Rates").1 = rates;
        files.push(("app/Aaa.sharp", first.to_string()));
        let edited = shop_project(&files);

        let (kept, clean, reused) = records_after_an_edit(&base, &edited);

        assert!(kept == clean, "the record after the edit differs from the record of a clean compile");
        assert_eq!(reused, 0);
    }

    /// A call that leaves out a library method's last arguments inlines the method's form for that call, which the
    /// library names apart from the form of a call that passes them all, as `cased#1`. The compiled file names the form
    /// it inlined, so a compile of the unchanged tree keeps it.
    #[test]
    fn a_compile_of_an_unchanged_tree_keeps_a_file_that_leaves_out_a_library_method_s_last_arguments() {
        let text = "namespace Sharp;\n\nextern global.ucfirst uses none;\nextern global.lcfirst uses none;\n\npublic class Text\n{\n    public static string cased(string text, bool lower = false) => lower ? global.lcfirst(text) : global.ucfirst(text);\n}\n";
        let title = "namespace App;\n\nimport Sharp.Text;\n\npublic class Title\n{\n    public string of(string name)\n    {\n        return Text.cased(name);\n    }\n}\n";
        let database = project(&[(TEXT_PATH, text), ("app/Title.sharp", title)]);
        let mut warm = analyzed(&database);
        let (first, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        warm.analyze_incremental(None).expect("the warm path runs");

        let (_, _, kept) = compile_keeping(&mut warm, last, &first, empty_stamp, |_| false);

        let compiled = accepted(&first, "app/Title.sharp");
        assert!(compiled.windows(b"ucfirst".len()).any(|window| window == b"ucfirst"), "the form is inlined");
        assert!(kept.contains("app/Title.sharp"), "{kept:?}");
    }

    /// `Desk`'s lambda names a function type whose effects come from `Ledger`'s body, two calls away. An edit of that
    /// body that changes no effect keeps `Desk`'s key without computing it, and one that gives it an effect computes it.
    /// Each compile writes what a clean compile of the edited tree writes.
    #[test]
    fn a_body_edit_that_changes_no_effect_computes_no_function_type_reader_s_key() {
        let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
        let clerk = "namespace App;\n\npublic class Clerk\n{\n    public int count(Meter meter) => new Ledger().tally(meter);\n}\n";
        let ledger = |tally: &str| {
            format!("namespace App;\n\npublic class Ledger\n{{\n    public int tally(Meter meter) => {tally};\n}}\n")
        };
        let desk = "namespace App;\n\npublic class Desk\n{\n    public Any? counter(Clerk clerk, Meter meter) => () => clerk.count(meter);\n}\n";
        let files = |tally: &str| {
            let ledger = ledger(tally);

            project(&[
                ("app/Meter.sharp", meter),
                ("app/Clerk.sharp", clerk),
                ("app/Ledger.sharp", ledger.as_str()),
                ("app/Desk.sharp", desk),
            ])
        };

        for (base, edit, computed) in [("meter.now() + 1", "1 + meter.now()", false), ("1", "meter.now()", true)] {
            let mut warm = analyzed(&files(base));
            let (before, last, _) =
                compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
            let last =
                CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
            let edited = files(edit);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");

            CURRENT_KEYS.with(|keys| keys.borrow_mut().clear());
            let (kept_compiled, _, _) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);
            let keys = CURRENT_KEYS.with(|keys| keys.borrow().clone());

            assert_eq!(
                standing(&kept_compiled, &before),
                whole(&compile(&mut analyzed(&edited), empty_stamp)),
                "{edit}"
            );
            assert_eq!(keys.contains(&"app/Desk.sharp".to_string()), computed, "{edit}: {keys:?}");
        }
    }

    /// The lowering reads the configuration, which no key holds, so the record of another configuration's compile
    /// keeps no compiled file, and neither does the record another checker build wrote.
    #[test]
    fn the_record_of_the_compiled_files_keeps_none_under_another_configuration_or_checker_build() {
        let (_, last, _) = compile_keeping(
            &mut analyzed(&shop_project(&shop(MONEY, RATE))),
            CompiledFiles::default(),
            &BTreeMap::new(),
            empty_stamp,
            |_| false,
        );
        let bytes = last.encode(CHECKER, [0; 16]).expect("the record encodes");

        assert_eq!(CompiledFiles::decode(&bytes, CHECKER, [0; 16]).files.len(), last.files.len());
        assert!(!last.files.is_empty());
        assert!(CompiledFiles::decode(&bytes, CHECKER, [1; 16]).files.is_empty());
        assert!(CompiledFiles::decode(&bytes, [1; 16], [0; 16]).files.is_empty());
    }

    /// A vendor file is no input of a compiled file, which `composer.lock` stands for, but a declaration a file reads
    /// from it is in the file's key, so a compile after a vendor edit lowers again each file that reads what changed.
    #[test]
    fn a_compile_after_a_vendor_edit_lowers_again_each_file_that_reads_the_edited_declaration() {
        let base = shop_project(&shop(MONEY, RATE));
        let mut files = shop(MONEY, RATE);
        let (_, tax) =
            files.iter_mut().find(|(name, _)| *name == "vendor/acme/tax/src/Tax.php").expect("the shop has Tax");
        *tax = TAX.replace("rate(): int", "rate(): float").replace("return 2;", "return 2.5;");
        let edited = shop_project(&files);
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        let (after, _, kept) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);

        assert!(!kept.contains("app/Order.sharp"), "{kept:?}");
        assert!(kept.contains("app/Unrelated.sharp"), "{kept:?}");
        assert_eq!(standing(&after, &before), whole(&compile(&mut analyzed(&edited), empty_stamp)));
    }

    /// An edit of a plain PHP file a PHP# file never reads, as a test of another part of the app, is no input of its
    /// compiled file, for the engine's check and for the next compile, which keeps the file without lowering it.
    #[test]
    fn an_edit_of_a_plain_php_file_a_file_never_reads_leaves_its_compiled_file_current() {
        let test = |members: &str| {
            format!("<?php\n\nnamespace Tests\\Api;\n\nfinal class LinkVisibilityTest\n{{\n{members}}}\n")
        };
        let files = |test: &str| project(&[("app/Order.sharp", ORDER), ("tests/api/LinkVisibilityTest.php", test)]);
        let base = files(&test("    public function test(): bool\n    {\n        return true;\n    }\n"));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        let inputs = input_paths(accepted(&before, "app/Order.sharp"));
        assert!(!inputs.iter().any(|input| input.starts_with("tests/")), "{inputs:?}");

        let edited = files(&test(
            "    public function test(): bool\n    {\n        return false;\n    }\n\n    public function other(): int\n    {\n        return 2;\n    }\n",
        ));
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (after, _, kept) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| false);

        assert_eq!(kept, BTreeSet::from(["app/Order.sharp".to_owned()]));
        assert!(matches!(after.get("app/Order.sharp"), Some(Compilation::Kept)), "{after:?}");
    }

    /// A compile whose caller vouches that each compiled file is the one the last compile wrote keeps a file whose key
    /// holds and whose inputs kept their stamps without reading it, and reads only a kept file an input of which changed,
    /// to restamp it. Each file then holds the bytes a clean compile of the edited project writes.
    #[test]
    fn a_compile_keeps_unread_each_intact_file_whose_inputs_kept_their_stamps() {
        let base = shop_project(&shop(MONEY, RATE));
        let edited = shop_project(&shop(MONEY, &RATE.replace("return 5;", "return 6;")));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        let (after, _, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

        assert!(matches!(after.get("app/Unrelated.sharp"), Some(Compilation::Kept)), "{after:?}");
        assert!(!read.contains("app/Unrelated.sharp"), "{read:?}");
        assert!(read.contains("app/Order.sharp"), "Order lists the edited plain PHP Rate as an input: {read:?}");
        let clean = compile(&mut analyzed(&edited), database_stamp(&edited));
        let resolved: BTreeMap<String, Compilation> = after
            .into_iter()
            .map(|(name, compilation)| match compilation {
                Compilation::Kept => {
                    let bytes = accepted(&before, &name).to_vec();
                    (name, Compilation::Accepted(bytes))
                }
                compilation => (name, compilation),
            })
            .collect();
        assert_eq!(whole(&engine_view(&resolved)), whole(&engine_view(&clean)));
    }

    /// A body edit to a file keeps each compiled file that reads its declarations, even when the compile read that file
    /// to check its key, so the newest generation's file stands and nothing writes it again.
    #[test]
    fn a_body_edit_to_a_file_others_read_by_declarations_keeps_their_compiled_files() {
        let base = shop_project(&shop(MONEY, RATE));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);

        let edited = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (after, _, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| false);

        for name in ["app/Order.sharp", "app/Rates.sharp", "app/Cash.sharp"] {
            assert!(read.contains(name), "{name} is read to check its key: {read:?}");
            assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
        }
    }

    /// Spec section 27: a body edit to a file leaves unread and unwritten each compiled file that reads its declarations
    /// or calls its bodies, which names the hash of those declarations, and a signature edit rewrites it with the new
    /// hash.
    #[test]
    fn a_body_edit_keeps_unread_each_file_that_reads_the_edited_file() {
        let base = shop_project(&shop(MONEY, RATE));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        let money = |compiled: &BTreeMap<String, Compilation>, name: &str| {
            inputs(accepted(compiled, name)).into_iter().find(|input| input.path == b"app/Money.sharp")
        };
        let money_declarations = header(accepted(&before, "app/Money.sharp")).unwrap().declarations_hash;
        assert_ne!(money_declarations, [0; 16]);
        assert_eq!(money(&before, "app/Rates.sharp").map(|input| input.declarations_hash), Some(money_declarations));
        assert_eq!(money(&before, "app/Order.sharp").map(|input| input.declarations_hash), Some(money_declarations));

        let edited = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (after, last, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

        assert_eq!(header(accepted(&after, "app/Money.sharp")).unwrap().declarations_hash, money_declarations);
        for name in ["app/Order.sharp", "app/Rates.sharp", "app/Cash.sharp", "app/Unrelated.sharp"] {
            assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
            assert!(!read.contains(name), "{name}: {read:?}");
        }

        let signature = shop_project(&shop(&MONEY.replace("int amount()", "int amount(int scale = 1)"), RATE));
        warm.update_database(signature.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (changed, _, _) = compile_keeping(&mut warm, last, &before, database_stamp(&signature), |_| true);

        let changed_declarations = header(accepted(&changed, "app/Money.sharp")).unwrap().declarations_hash;
        assert_ne!(changed_declarations, money_declarations);
        assert_eq!(money(&changed, "app/Rates.sharp").map(|input| input.declarations_hash), Some(changed_declarations));
    }

    const SHELF: &str = "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n";

    /// A body edit to `Bag`, which the law of `Shelf` reaches, builds the input paths of `Bag`, lowered again, and of
    /// `Shelf`, which names `Bag`'s stamp. `Unrelated` names no input that changed, so it keeps the inputs its record
    /// holds and builds none.
    #[test]
    fn an_edit_compile_builds_the_input_paths_of_the_edited_file_and_of_each_file_that_names_it_alone() {
        let files = |count: &str| {
            vec![
                (
                    "app/Bag.sharp",
                    format!("namespace App;\n\npublic class Bag\n{{\n    public int count() => {count};\n}}\n"),
                ),
                ("app/Shelf.sharp", SHELF.to_string()),
                ("app/Unrelated.sharp", UNRELATED.to_string()),
            ]
        };
        let base = shop_project(&files("1"));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        let edited = shop_project(&files("2"));
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        warm.inputs_built.lock().unwrap().clear();

        let (after, _, _) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

        assert!(matches!(after.get("app/Unrelated.sharp"), Some(Compilation::Kept)), "{after:?}");
        assert_eq!(inputs_built(&warm), BTreeSet::from(["app/Bag.sharp".to_owned(), "app/Shelf.sharp".to_owned()]));
    }

    /// The project the input and key tests edit, with `module` as the module of `App`, the namespace of every
    /// `.sharp` file in it.
    fn shop_with_module(module: &str) -> Vec<(&'static str, String)> {
        let mut files = shop(MONEY, RATE);
        files.push(("app/Module.sharp", format!("namespace App;\n\nmodule\n{{\n{module}}}\n")));
        files
    }

    /// The compilations of a compile of `edited` after a compile of `base`, and the files whose compiled files it read.
    fn compiled_after_edit(
        base: &[(&'static str, String)],
        edited: &[(&'static str, String)],
    ) -> (BTreeMap<String, Compilation>, BTreeMap<String, Compilation>, BTreeSet<String>) {
        let base = shop_project(base);
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        let edited = shop_project(edited);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (after, _, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

        (before, after, read)
    }

    /// A compile leaves the state of each file the recheck before it did not analyze again as the last store holds it,
    /// and so does the population of each entry that comes out of it as it was, as a bounded class's and a sealed
    /// interface's implementer's do on every population, and of the reference graphs. So the store after a compile of a
    /// body edit of `app/Unrelated.sharp` encodes that file's part and the service's state alone again.
    #[test]
    fn a_store_after_the_compile_of_a_body_edit_encodes_again_only_the_edited_file_s_part() {
        let shop_with_bounds = || {
            let mut files = shop(MONEY, RATE);
            files.extend([
                (
                    "app/Box.sharp",
                    "namespace App;\n\npublic class Box<T : Money>\n{\n    public Box(public T item { get; })\n    {\n    }\n}\n"
                        .to_string(),
                ),
                (
                    "app/Interaction.sharp",
                    "namespace App;\n\npublic sealed interface Interaction\n{\n    string name();\n}\n".to_string(),
                ),
                (
                    "app/PopupInteraction.sharp",
                    "namespace App;\n\npublic class PopupInteraction : Interaction\n{\n    public string name() => \"Popup\";\n}\n"
                        .to_string(),
                ),
            ]);
            files
        };
        let base = shop_project(&shop_with_bounds());
        let mut service = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut service, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        let store = tempfile::tempdir().unwrap();
        let objects = mago_objects::Objects::at(store.path());
        service.persist(b"key", 0, &objects).expect("the state is stored");

        let mut files = shop_with_bounds();
        files.retain(|(name, _)| *name != "app/Unrelated.sharp");
        files.push(("app/Unrelated.sharp", UNRELATED.replace("return 1;", "return 2;")));
        let edited = shop_project(&files);
        service.update_database(edited.read_only());
        service.analyze_incremental(None).expect("the recheck runs");
        compile_keeping(&mut service, last, &before, database_stamp(&edited), |_| true);
        service.persist(b"key", 0, &objects).expect("the state is stored");

        let encoded = service.encoded_parts.lock().unwrap().clone();
        let mut names: Vec<&str> = files
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| encoded.contains(&super::super::part_name(FileId::new(name.as_bytes()))))
            .collect();
        for (blob, label) in [
            (super::super::SHARED, "the shared part"),
            (super::super::STATE, "the state"),
            (super::super::REFERENCES, "the reference graphs"),
        ] {
            if encoded.contains(blob) {
                names.push(label);
            }
        }
        assert_eq!((names, encoded.len()), (vec!["app/Unrelated.sharp", "the state"], 2));
    }

    /// Spec sections 27 and 32: a file reads the modules of its namespaces only through their `imports` lines and
    /// bindings, so a newline appended to `app/Module.sharp` compiles the module again and leaves every other compiled
    /// file unread and unwritten.
    #[test]
    fn a_newline_in_a_module_rewrites_only_that_module_s_compiled_file() {
        let module = "    singleton Money = Money;\n";
        let (_, after, read) =
            compiled_after_edit(&shop_with_module(module), &shop_with_module(&format!("{module}\n")));

        assert!(matches!(after.get("app/Module.sharp"), Some(Compilation::Accepted(_))), "{after:?}");
        let sharp: Vec<&String> = after
            .keys()
            .filter(|name| Path::new(name).extension().is_some_and(|extension| extension == "sharp"))
            .collect();
        assert!(sharp.len() > 5, "{sharp:?}");
        for name in sharp.into_iter().filter(|name| *name != "app/Module.sharp") {
            assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
            assert!(!read.contains(name), "{name}: {read:?}");
        }
    }

    /// Spec section 32: a module's `imports` line limits what each file of its namespace imports, so one added to
    /// `app/Module.sharp` makes each compiled file below it stale, and each names the module's new declarations.
    #[test]
    fn an_import_added_to_a_module_makes_each_file_below_it_stale() {
        let module = "    singleton Money = Money;\n";
        let (before, after, _) = compiled_after_edit(
            &shop_with_module(module),
            &shop_with_module(&format!("    imports Acme, Lib;\n{module}")),
        );

        let declarations = header(accepted(&after, "app/Module.sharp")).unwrap().declarations_hash;
        assert_ne!(declarations, header(accepted(&before, "app/Module.sharp")).unwrap().declarations_hash);
        for name in ["app/Money.sharp", "app/Order.sharp", "app/Cash.sharp", "app/Rates.sharp", "app/Unrelated.sharp"] {
            let module = inputs(accepted(&after, name)).into_iter().find(|input| input.path == b"app/Module.sharp");
            assert_eq!(module.map(|input| input.declarations_hash), Some(declarations), "{name}");
        }
    }

    /// Each compiled file of `compiled` as the engine decides whether to run it: an input that names the hash of an
    /// import's declarations counts by that hash, whatever stamp it holds, so a file the compile keeps unread after a
    /// body edit to such an import compares equal to the file a clean compile writes.
    fn engine_view(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<String, Compilation> {
        compiled
            .iter()
            .map(|(name, compilation)| match compilation {
                Compilation::Accepted(bytes) => {
                    let header = header(bytes).expect("the header is valid");
                    let inputs: Vec<Input> = inputs(bytes)
                        .into_iter()
                        .map(|input| {
                            if input.declarations_hash == [0; 16] {
                                input
                            } else {
                                Input { size: 0, mtime_ns: 0, hash: [0; 16], ..input }
                            }
                        })
                        .collect();
                    let bytes =
                        unit::restamp(bytes, header.declarations_hash, &inputs).expect("a compiled file restamps");
                    (name.clone(), Compilation::Accepted(bytes))
                }
                Compilation::Refused(issues) => (name.clone(), Compilation::Refused(issues.clone())),
                Compilation::Kept => (name.clone(), Compilation::Kept),
            })
            .collect()
    }

    fn declarations(codebase: &CodebaseMetadata, signature: &FileSignature) -> Vec<SymbolIdentifier> {
        signature
            .ast_nodes
            .iter()
            .flat_map(|node| {
                std::iter::once((node.name, empty_word())).chain(
                    node.children.iter().map(|child| (node.name, super::super::member_key(codebase, node.name, child))),
                )
            })
            .collect()
    }

    /// For each file of `service`, the source files whose signature edit makes the warm path re-analyze it, found
    /// forward: each source file runs the warm path's cascade with every declaration it holds changed, then the warm
    /// path's rule for the files it skips.
    fn forward_reached_by(service: &mut IncrementalAnalysisService) -> BTreeMap<String, BTreeSet<String>> {
        let database = &service.database;
        let name = |file_id: &FileId| {
            String::from_utf8_lossy(&database.get(file_id).expect("a file exists").name).into_owned()
        };
        let every_declaration: Vec<SymbolIdentifier> = service
            .codebase
            .file_signatures
            .values()
            .flat_map(|signature| declarations(&service.codebase, signature))
            .collect();
        let files: Vec<FileId> =
            database.files().filter(|file| file.file_type != FileType::Builtin).map(|file| file.id).collect();

        let mut reached_by: BTreeMap<String, BTreeSet<String>> =
            files.iter().map(|file_id| (name(file_id), BTreeSet::new())).collect();
        for edited in database.files().filter(|file| is_source(file)) {
            let Some(signature) = service.codebase.get_file_signature(&edited.id) else {
                continue;
            };
            let diff = CodebaseDiff::new()
                .with_keep(every_declaration.iter().copied())
                .with_changed(declarations(&service.codebase, signature));
            service.codebase.safe_symbols.clear();
            service.codebase.safe_symbol_members.clear();
            let unchanged: Vec<FileId> = files.iter().copied().filter(|file_id| *file_id != edited.id).collect();
            let (invalid_files, _) = service.codebase.mark_safe_symbols(&diff, &service.native_symbol_references);

            let codebase = &service.codebase;
            let reached_files = unchanged.iter().filter(|file_id| {
                service.database.get(file_id).is_ok_and(|file| invalid_files.contains(&word(file.name.as_ref())))
                    || codebase.get_file_signature(file_id).is_some_and(|signature| {
                        declarations(codebase, signature).iter().any(|(class, member)| {
                            !class.is_empty()
                                && if member.is_empty() {
                                    !codebase.safe_symbols.contains(class)
                                } else {
                                    !codebase.safe_symbol_members.contains(&(*class, *member))
                                }
                        })
                    })
            });
            for reached in reached_files {
                reached_by.get_mut(&name(reached)).expect("every file is listed").insert(name(&edited.id));
            }
        }

        reached_by
    }

    /// Fails with each file whose source files the backward walk finds differently from the forward cascade. Returns
    /// how many pairs of a file and a source file whose edit reaches it the walks agree on.
    fn assert_the_walks_agree(label: &str, database: &Database<'static>) -> usize {
        let mut service = analyzed(database);
        let forward = forward_reached_by(&mut service);

        let dependencies = Dependencies::new(&service, service.declarations_name());
        let name = |file_id: &FileId| {
            String::from_utf8_lossy(&service.database.get(file_id).expect("a file exists").name).into_owned()
        };
        let mut differences = Vec::new();
        let mut pairs = 0;
        for (file, expected) in &forward {
            let found: BTreeSet<String> =
                dependencies.reached_by(FileId::new(file.as_bytes())).iter().map(name).collect();
            pairs += expected.len();
            if found != *expected {
                differences.push(format!(
                    "{file}: the backward walk misses {:?} and adds {:?}",
                    expected.difference(&found).collect::<Vec<_>>(),
                    found.difference(expected).collect::<Vec<_>>()
                ));
            }
        }

        assert!(differences.is_empty(), "{label}:\n{}", differences.join("\n"));

        pairs
    }

    #[test]
    fn the_backward_walk_finds_what_the_forward_cascade_finds_in_every_fixture() {
        let reader = "namespace App;\n\npublic class Reader\n{\n    public int read(Cash cash)\n    {\n        return cash.amount();\n    }\n}\n";
        let mut fixtures: Vec<(String, Database<'static>)> =
            vec![("the shop".to_string(), shop_project(&shop(MONEY, RATE)))];
        for edit in edits() {
            let mut files = shop(&edit.money, &edit.rate);
            if edit.deleted {
                files.retain(|(name, _)| *name != edit.edited);
            }
            fixtures.push((format!("the shop after {}", edit.name), shop_project(&files)));
        }
        let mut aliased = shop(MONEY, RATE);
        aliased.push(("lib/aliases.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'Lib\\\\Pace');\n".to_string()));
        fixtures.push(("the shop with an alias".to_string(), shop_project(&aliased)));
        let mut read = shop(MONEY, RATE);
        read.push(("app/Reader.sharp", reader.to_string()));
        fixtures.push(("the shop with an inherited member read".to_string(), shop_project(&read)));
        fixtures.push(("the library".to_string(), project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)])));
        fixtures.push((
            "a PHP# file at the head of a chain through types named only in the signatures of members".to_string(),
            project(&[
                (
                    "app/Hint.sharp",
                    "namespace App;\n\nimport Lib.A;\n\npublic class Hint\n{\n    public int take(A a)\n    {\n        return 1;\n    }\n}\n",
                ),
                (
                    "lib/A.php",
                    "<?php\n\nnamespace Lib;\n\nclass A\n{\n    public function f(?B $b = null): void {}\n}\n",
                ),
                (
                    "lib/B.php",
                    "<?php\n\nnamespace Lib;\n\nclass B\n{\n    public function g(?D $d = null): void {}\n}\n",
                ),
                ("lib/D.php", "<?php\n\nnamespace Lib;\n\nclass D\n{\n}\n"),
            ]),
        ));
        fixtures.push((
            "a package class that extends a project class".to_string(),
            project(&[
                ("lib/Base.php", "<?php\n\nnamespace Lib;\n\nclass Base\n{\n}\n"),
                ("vendor/acme/fee/src/Fee.php", "<?php\n\nnamespace Acme;\n\nclass Fee extends \\Lib\\Base\n{\n}\n"),
            ]),
        ));

        let pairs: usize = fixtures.iter().map(|(label, database)| assert_the_walks_agree(label, database)).sum();
        assert!(pairs > fixtures.len(), "the fixtures hold {pairs} pairs, too few for the walks to differ on");
    }

    /// A xorshift generator, so a generated project is the same on every run.
    struct Random(u64);

    impl Random {
        /// A number below `bound`.
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;

            usize::try_from(self.0 % bound.max(1) as u64).expect("a number below a usize fits in one")
        }

        /// One time in three, one of the indexes below `below` that `wanted` accepts, and otherwise none. Most
        /// declarations then have no parent, interface or trait, so they form a forest of shallow trees, as in real
        /// code, and not one tree whose root reaches every declaration.
        fn earlier(&mut self, below: usize, wanted: impl Fn(usize) -> bool) -> Option<usize> {
            let candidates: Vec<usize> = (0..below).filter(|index| wanted(*index)).collect();

            (!candidates.is_empty() && self.below(3) == 0).then(|| candidates[self.below(candidates.len())])
        }
    }

    /// What the generated file at an index declares.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Generated {
        Interface,
        Trait,
        Script,
        Class,
    }

    impl Generated {
        fn at(index: usize) -> Self {
            match index % 10 {
                0 => Self::Interface,
                1 => Self::Trait,
                2 => Self::Script,
                _ => Self::Class,
            }
        }
    }

    /// A deterministic project of `count` PHP files whose classes, interfaces, traits, functions and top-level code
    /// reference each other at random through parents, signatures, bodies and constants. Every tenth file sits under
    /// `vendor/`.
    fn generated_project(count: usize, seed: u64) -> Vec<(String, String)> {
        let mut random = Random(seed);
        let class = |random: &mut Random| {
            let start = random.below(count);
            let index = (start..count).chain(0..start).find(|index| Generated::at(*index) == Generated::Class);
            format!("Class{}", index.expect("a generated project holds a class"))
        };
        // Most declared types are scalars, so a signature edit reaches part of the project, as it does in real code,
        // and not nearly all of it.
        let type_hint = |random: &mut Random| {
            if random.below(4) != 0 {
                return "int".to_string();
            }

            let index = random.below(count);
            match Generated::at(index) {
                Generated::Interface => format!("Interface{index}"),
                Generated::Class => format!("Class{index}"),
                Generated::Trait | Generated::Script => "int".to_string(),
            }
        };
        let signature = |random: &mut Random, name: &str| {
            format!("function {name}(?{} $x = null): ?{}", type_hint(random), type_hint(random))
        };
        let body = |random: &mut Random| {
            format!(
                "    {{\n        $value = {}::VALUE;\n        (new {}())->m0();\n\n        return null;\n    }}\n",
                class(random),
                class(random)
            )
        };

        (0..count)
            .map(|index| {
                let contents = match Generated::at(index) {
                    Generated::Interface => {
                        let parent = random
                            .earlier(index, |earlier| Generated::at(earlier) == Generated::Interface)
                            .map(|parent| format!(" extends Interface{parent}"))
                            .unwrap_or_default();
                        format!("interface Interface{index}{parent}\n{{\n    public {};\n}}\n", signature(&mut random, "m0"))
                    }
                    Generated::Trait => format!(
                        "trait Trait{index}\n{{\n    public const TRAIT_VALUE = {index};\n\n    public {}\n{}}}\n",
                        signature(&mut random, &format!("t{index}")),
                        body(&mut random)
                    ),
                    Generated::Script => format!(
                        "{}\n{}\n$script = new {}();\n$script->m0();\necho {}::VALUE;\n",
                        signature(&mut random, &format!("f{index}")),
                        body(&mut random),
                        class(&mut random),
                        class(&mut random)
                    ),
                    Generated::Class => {
                        let parent = random
                            .earlier(index, |earlier| Generated::at(earlier) == Generated::Class)
                            .map(|parent| format!(" extends Class{parent}"))
                            .unwrap_or_default();
                        let interface = random
                            .earlier(index, |earlier| Generated::at(earlier) == Generated::Interface)
                            .map(|interface| format!(" implements Interface{interface}"))
                            .unwrap_or_default();
                        let trait_use = random
                            .earlier(index, |earlier| Generated::at(earlier) == Generated::Trait)
                            .map(|trait_use| format!("    use Trait{trait_use};\n\n"))
                            .unwrap_or_default();
                        let property = format!("    public ?{} $property = null;\n", type_hint(&mut random));
                        let methods: Vec<String> = (0..=random.below(3))
                            .map(|method| {
                                format!("\n    public {}\n{}", signature(&mut random, &format!("m{method}")), body(&mut random))
                            })
                            .collect();
                        format!(
                            "class Class{index}{parent}{interface}\n{{\n{trait_use}    public const VALUE = {index};\n\n{property}{}}}\n",
                            methods.concat()
                        )
                    }
                };
                let folder = if index % 10 == 9 { "vendor/acme/generated/src" } else { "src" };

                (format!("{folder}/File{index}.php"), format!("<?php\n\nnamespace G;\n\n{contents}"))
            })
            .collect()
    }

    #[test]
    fn the_backward_walk_finds_what_the_forward_cascade_finds_in_a_generated_project() {
        let count = 300;
        for seed in [0x9E37_79B9_7F4A_7C15, 0x2545_F491_4F6C_DD1D] {
            let files = generated_project(count, seed);
            let database =
                project(&files.iter().map(|(name, contents)| (name.as_str(), contents.as_str())).collect::<Vec<_>>());

            let pairs = assert_the_walks_agree(&format!("the project generated from {seed:#x}"), &database);
            assert!(
                (count..count * count / 2).contains(&pairs),
                "{seed:#x}: {pairs} pairs, so edits reach too few files or nearly every file"
            );
        }
    }

    /// A law whose `add` calls `Rounding.sum`, which calls `Digits.keep` in a third file, beside a file no law reaches.
    fn lawful_project() -> Database<'static> {
        project(&[
            (
                "app/Shared/Money.sharp",
                "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }, public string currency { get; }) { }\n    public Money add(Money other) => new Money(Rounding.sum(this.amount, other.amount), this.currency);\n\n    law addKeepsCurrency(Money a, Money b) => a.add(b).currency == a.currency;\n}\n",
            ),
            (
                "app/Shared/Rounding.sharp",
                "namespace App.Shared;\n\npublic class Rounding\n{\n    public static int sum(int a, int b) => Digits.keep(a + b);\n}\n",
            ),
            (
                "app/Shared/Digits.sharp",
                "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n}\n",
            ),
            ("app/Order.sharp", ORDER),
        ])
    }

    /// Once the laws are translated, a compile keeps what the analysis gave the lowering only of each file a law reaches,
    /// which [`IncrementalAnalysisService::law_refusals`] reads after it, so that analyzes none again.
    #[test]
    fn a_compile_keeps_the_lowering_inputs_of_the_files_a_law_reaches_alone() {
        let database = lawful_project();
        let mut service = analyzed_for_lowering(&database);

        compile(&mut service, empty_stamp);
        let kept: BTreeSet<String> = service
            .file_states
            .iter()
            .filter(|(_, state)| state.lowering_input.is_some())
            .map(|(file_id, _)| {
                String::from_utf8_lossy(&service.database().get(file_id).expect("the file exists").name).into_owned()
            })
            .collect();
        service.law_refusals().expect("the laws are translated");

        assert_eq!(
            kept,
            BTreeSet::from(["app/Shared/Digits.sharp", "app/Shared/Money.sharp", "app/Shared/Rounding.sharp"])
                .into_iter()
                .map(String::from)
                .collect()
        );
        assert_eq!(analyzed_to_lower(&service), BTreeSet::new());
    }

    /// Spec section 28: a law is proven from its `.sharp` file alone, so its file's inputs are the sources its laws
    /// reach, and no Lean file beside it.
    #[test]
    fn a_law_file_lists_every_source_its_law_reaches_as_inputs() {
        let database = lawful_project();
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        let money = input_paths(accepted(&compiled, "app/Shared/Money.sharp"));
        for input in ["app/Shared/Rounding.sharp", "app/Shared/Digits.sharp"] {
            assert!(money.iter().any(|path| path == input), "{input} is missing from {money:?}");
        }
        assert!(!money.iter().any(|path| path == "app/Shared/Money.lean"), "{money:?}");
    }

    /// A law of `Shelf` reaches `Bag`, whose header names `Iterable<string>`, which names no class, so the translation
    /// of `Bag` reads the classes of its header as the checker does and both files compile.
    #[test]
    fn a_class_a_law_reaches_compiles_with_iterable_in_its_header() {
        let database = project(&[
            (
                "app/Bag.sharp",
                "namespace App;\n\npublic class Bag : Iterable<string>, Countable\n{\n    public Iterable<string> elements() => [\"tea\"];\n\n    public int count() => 1;\n}\n",
            ),
            (
                "app/Shelf.sharp",
                "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
            ),
        ]);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        accepted(&compiled, "app/Bag.sharp");
        accepted(&compiled, "app/Shelf.sharp");
    }

    /// `Row`'s base class is missing, so the analysis finds no `key` on it, and the call of it in `Reader` is the error
    /// that refuses `Reader`, never a lowering that panics.
    #[test]
    fn a_call_of_a_member_of_a_class_whose_base_class_is_missing_refuses_its_file() {
        let database = project(&[
            ("app/Row.sharp", "namespace App;\n\npublic class Row : Missing\n{\n}\n"),
            (
                "app/Reader.sharp",
                "namespace App;\n\npublic class Reader\n{\n    public Any? key(Row row) => row.key();\n}\n",
            ),
        ]);
        let mut service = analyzed(&database);

        let compiled = compile(&mut service, empty_stamp);

        let Some(Compilation::Refused(errors)) = compiled.get("app/Reader.sharp") else {
            panic!("app/Reader.sharp is not refused: {compiled:?}");
        };
        let codes: Vec<Option<&str>> = errors.iter().map(|issue| issue.code.as_deref()).collect();
        assert_eq!(codes, [Some("non-existent-method")], "{errors:?}");
    }

    /// A law reaches only what the members it reaches run. An attribute's constructor never runs as part of them, so
    /// the law of `Level`, whose class and whose `meets` carry `[Tag]`, reaches neither `Tag` nor the `Bag` it holds,
    /// and its translation names no declaration of their files. `Shelf` and its `count` carry `[Tag]` too, and `count`
    /// builds a `Tag`, so the law of `Shelf` reaches both files.
    #[test]
    fn a_law_reaches_no_attribute_of_what_it_reaches_and_every_class_its_code_builds() {
        let database = project(&[
            (
                "app/Level.sharp",
                "namespace App;\n\n[Tag]\npublic enum Level\n{\n    case View;\n    case Edit;\n\n    [Tag]\n    public bool meets(Level other) => this == other;\n\n    law meetsItself(Level a) => a.meets(a);\n}\n",
            ),
            (
                "app/Shelf.sharp",
                "namespace App;\n\n[Tag]\npublic class Shelf\n{\n    [Tag]\n    public int count()\n    {\n        const made = new Tag();\n        return 1;\n    }\n\n    law countsOne(Shelf shelf) => shelf.count() == 1;\n}\n",
            ),
            (
                "app/Tag.sharp",
                "namespace App;\n\n[Attribute(Attribute.TARGET_CLASS | Attribute.TARGET_METHOD)]\npublic class Tag\n{\n    public Bag bag { get; } = new Bag();\n}\n",
            ),
            ("app/Bag.sharp", "namespace App;\n\npublic class Bag\n{\n    public int size() => 1;\n}\n"),
        ]);
        let service = analyzed(&database);

        let reach = Reach::new(&service.codebase, &service.native_symbol_references);

        let reached =
            |law: &str, file: &str| reach.files(FileId::new(law.as_bytes())).contains(&FileId::new(file.as_bytes()));
        assert!(reached("app/Level.sharp", "app/Level.sharp"));
        assert!(!reached("app/Level.sharp", "app/Tag.sharp"));
        assert!(!reached("app/Level.sharp", "app/Bag.sharp"));
        assert!(reached("app/Shelf.sharp", "app/Tag.sharp"));
        assert!(reached("app/Shelf.sharp", "app/Bag.sharp"));
    }

    /// Spec section 32: a file whose check resolves services through modules names the module files of every namespace
    /// it resolves through as inputs, with no file at most of them, so the engine refuses it after one is edited,
    /// added or deleted. `app/Shop/Module.sharp` binds `Panel` of `App.Shop.Admin`, whose `Mailer` comes from
    /// `app/Shop/Admin/Module.sharp`.
    #[test]
    fn a_module_test_module_or_listener_file_names_the_module_files_it_resolves_services_through() {
        let database = project(&[
            ("app/Mail/Mailer.sharp", "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n"),
            ("app/Mail/SmtpMailer.sharp", "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n"),
            (
                "app/Shop/Admin/Panel.sharp",
                "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n",
            ),
            (
                "app/Shop/Admin/Module.sharp",
                "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{\n    singleton Mailer = SmtpMailer;\n}\n",
            ),
            (
                "app/Shop/Module.sharp",
                "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\nimport App.Shop.Admin.Panel;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n    singleton Panel = Panel;\n}\n",
            ),
            (
                "app/Shop/Module.Production.sharp",
                "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule : App.Shop\n{\n    singleton Mailer = SmtpMailer;\n}\n",
            ),
            (
                "vendor/phpunit/phpunit/src/Framework/TestCase.php",
                "<?php\n\nnamespace PHPUnit\\Framework;\n\nabstract class TestCase\n{\n}\n",
            ),
            (
                "tests/Shop/PanelTest.sharp",
                "namespace Tests.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\nimport PHPUnit.Framework.TestCase;\n\nmodule : App.Shop\n{\n    transient Mailer = SmtpMailer;\n}\n\npublic class PanelTest : TestCase\n{\n}\n",
            ),
            ("app/Shop/OrderPaid.sharp", "namespace App.Shop;\n\npublic event OrderPaid(int orderId);\n"),
            (
                "app/Shop/Tick.sharp",
                "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Tick\n{\n    public Tick(private Mailer mailer) { }\n\n    public void count() on OrderPaid { }\n}\n",
            ),
        ]);

        let compiled = compile(&mut analyzed(&database), database_stamp(&database));
        // Each module file the inputs of `name` name, and whether a file is at it, as its stamp says.
        let modules = |name: &str| -> Vec<(String, bool)> {
            inputs(accepted(&compiled, name))
                .into_iter()
                .filter(|input| input.path.ends_with(b".sharp"))
                .filter(|input| input.path.starts_with(b"Module.") || input.path.windows(8).any(|w| w == b"/Module."))
                .map(|input| (String::from_utf8_lossy(&input.path).into_owned(), input.hash != [0; 16]))
                .collect()
        };
        let names_each = |name: &str, paths: &[&str]| {
            let named = modules(name);
            for path in paths {
                let present = database.read_only().get(&FileId::new(path.as_bytes())).is_ok();
                assert!(named.contains(&((*path).to_owned(), present)), "{name} misses {path}: {named:?}");
            }
        };

        // A module names its folder's modules and those of each class its bindings build: `app/Mail/` for
        // `SmtpMailer` and `app/Shop/Admin/` for `Panel`.
        let base = ["app/Mail/Module.sharp", "app/Module.sharp", "app/Shop/Admin/Module.sharp"];
        names_each("app/Shop/Module.sharp", &[&base[..], &["app/Shop/Module.sharp"]].concat());
        assert!(
            !modules("app/Shop/Module.sharp").iter().any(|(path, _)| path == "app/Module.Production.sharp"),
            "a base module reads no environment's modules"
        );
        // An environment module also names its environment's module of each of those folders.
        names_each(
            "app/Shop/Module.Production.sharp",
            &[
                &base[..],
                &[
                    "app/Shop/Module.sharp",
                    "app/Mail/Module.Production.sharp",
                    "app/Module.Production.sharp",
                    "app/Shop/Admin/Module.Production.sharp",
                    "app/Shop/Module.Production.sharp",
                ],
            ]
            .concat(),
        );
        // A test module names its own folders' modules and those of the namespace it overrides.
        names_each(
            "tests/Shop/PanelTest.sharp",
            &[&base[..], &["app/Shop/Module.sharp", "tests/Module.sharp", "tests/Shop/Module.sharp"]].concat(),
        );
        // A listener names the modules its constructor's services come from.
        names_each("app/Shop/Tick.sharp", &["app/Module.sharp", "app/Shop/Module.sharp"]);
        // A bound class's own check reads only the modules of its own folders, whose `imports` lines limit its imports.
        assert_eq!(
            modules("app/Shop/Admin/Panel.sharp"),
            [
                ("app/Module.sharp".to_owned(), false),
                ("app/Shop/Admin/Module.sharp".to_owned(), true),
                ("app/Shop/Module.sharp".to_owned(), true),
            ]
        );
    }

    /// A project whose program `tests/lib/Link.sharp` declares `App.Testing.Lib` in a test folder, and takes the
    /// `Runtime` `app/Module.sharp` binds, with `module` as that module's bindings.
    fn testing_link(module: &str) -> Vec<(&'static str, String)> {
        vec![
            ("app/Shared/Runtime.sharp", "namespace App.Shared;\n\npublic interface Runtime\n{\n}\n".to_owned()),
            ("app/Shared/LiveRuntime.sharp", "namespace App.Shared;\n\npublic class LiveRuntime : Runtime\n{\n}\n".to_owned()),
            ("app/Shared/QuietRuntime.sharp", "namespace App.Shared;\n\npublic class QuietRuntime : Runtime\n{\n}\n".to_owned()),
            (
                "app/Module.sharp",
                format!("namespace App;\n\nimport App.Shared.Runtime;\nimport App.Shared.LiveRuntime;\nimport App.Shared.QuietRuntime;\n\nmodule\n{{\n    {module}\n}}\n"),
            ),
            (
                "tests/lib/Link.sharp",
                "namespace App.Testing.Lib;\n\nimport App.Shared.Runtime;\n\npublic class Link\n{\n    public Link(private Runtime runtime) { }\n\n    public void main()\n    {\n    }\n}\n".to_owned(),
            ),
        ]
    }

    /// Spec section 32: a program's services come from the modules of its namespace and of each namespace above it,
    /// wherever its file is, so an edit to `App`'s module makes stale the program of `App.Testing.Lib` under `tests/lib`,
    /// and a file added beside the module makes nothing else stale.
    #[test]
    fn an_edit_to_a_module_makes_stale_each_program_of_its_namespace_wherever_its_file_is() {
        let base = shop_project(&testing_link("singleton Runtime = LiveRuntime;"));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
        let link = input_paths(accepted(&before, "tests/lib/Link.sharp"));
        assert!(link.contains(&"app/Module.sharp".to_owned()), "{link:?}");

        let edited = shop_project(&testing_link("singleton Runtime = QuietRuntime;"));
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (after, last, _) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);
        assert!(!matches!(after.get("tests/lib/Link.sharp"), Some(Compilation::Kept)), "{after:?}");

        let mut files = testing_link("singleton Runtime = QuietRuntime;");
        files.push(("app/Foo.sharp", "namespace App;\n\npublic class Foo\n{\n}\n".to_owned()));
        let added = shop_project(&files);
        warm.update_database(added.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let previous: BTreeMap<String, Compilation> = after
            .into_iter()
            .map(|(name, compilation)| match compilation {
                Compilation::Kept => {
                    let bytes = accepted(&before, &name).to_vec();
                    (name, Compilation::Accepted(bytes))
                }
                compilation => (name, compilation),
            })
            .collect();
        let (grown, _, _) = compile_keeping(&mut warm, last, &previous, database_stamp(&added), |_| true);
        let lowered: Vec<&String> = grown
            .iter()
            .filter(|(name, compilation)| *name != "app/Foo.sharp" && !matches!(compilation, Compilation::Kept))
            .map(|(name, _)| name)
            .collect();
        assert!(lowered.is_empty(), "adding app/Foo.sharp made stale {lowered:?}");
    }

    /// Spec section 32: a module added for a namespace sits in a folder that holds a file of the namespace, or in a
    /// PSR-4 parent of one, so a program names the `Module.sharp` of each such folder of its namespace and of each
    /// namespace above it, stamped absent while no file is there. `app/` holds no file of `App`, and is `App`'s
    /// folder as the parent of `app/Shared/`, which holds `App.Shared`.
    #[test]
    fn a_program_names_the_module_file_each_folder_of_its_namespaces_would_hold() {
        let database = project(&[
            ("app/Shared/Runtime.sharp", "namespace App.Shared;\n\npublic interface Runtime\n{\n}\n"),
            (
                "tests/lib/Link.sharp",
                "namespace App.Testing.Lib;\n\npublic class Link\n{\n    public void main()\n    {\n    }\n}\n",
            ),
        ]);

        let compiled = compile(&mut analyzed(&database), database_stamp(&database));

        let modules: Vec<(String, bool)> = inputs(accepted(&compiled, "tests/lib/Link.sharp"))
            .into_iter()
            .filter(|input| input.path.ends_with(b"Module.sharp"))
            .map(|input| (String::from_utf8_lossy(&input.path).into_owned(), input.hash != [0; 16]))
            .collect();
        assert_eq!(modules, [("app/Module.sharp".to_owned(), false), ("tests/lib/Module.sharp".to_owned(), false)]);
    }

    #[test]
    fn a_file_the_lean_step_refuses_gets_its_issues_and_no_compiled_file() {
        let database = lawful_project();
        let mut service = analyzed(&database);
        let money = FileId::new(b"app/Shared/Money.sharp");

        let compiled = fresh(
            &mut service,
            empty_stamp,
            |_, _, _| {
                let mut issues = IssueCollection::default();
                issues.push(Issue::error("Law addKeepsCurrency is not proven."));
                Ok(HashMap::from_iter([(money, issues)]))
            },
            &Library::default(),
            |issues| issues,
        )
        .expect("the compile runs");

        for (file_id, compilation) in &compiled {
            match compilation {
                Compilation::Refused(issues) if *file_id == money => {
                    assert_eq!(messages(issues), ["Law addKeepsCurrency is not proven."]);
                }
                Compilation::Accepted(_) if *file_id != money => {}
                other => panic!("{file_id:?}: {other:?}"),
            }
        }
    }

    /// The law check gets each file the analysis reported an error in, as `law_refusals` does, whether or not its
    /// errors refuse it: a law that reaches it is refused for its errors, and one that reaches a file with none that
    /// was left untranslated, as one whose lowering panicked, is the checker's bug.
    #[test]
    fn the_law_check_gets_each_file_the_analysis_reported_an_error_in() {
        let database = project(&[
            (
                "app/Shared/Money.sharp",
                "namespace App.Shared;\n\npublic class Money\n{\n    public static int kept(int a) => Digits.keep(a);\n\n    law keeps(int a) => Money.kept(a) == a;\n}\n",
            ),
            (
                "app/Shared/Digits.sharp",
                "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n\n    public static int broken() => \"text\";\n}\n",
            ),
        ]);
        let digits = FileId::new(b"app/Shared/Digits.sharp");
        let refusing_none = |_: IssueCollection| IssueCollection::default();
        for refusing in [(|issues| issues) as fn(IssueCollection) -> IssueCollection, refusing_none] {
            let mut service = analyzed(&database);
            let mut checked = None;

            fresh(
                &mut service,
                empty_stamp,
                |_, _, errored| {
                    checked = Some(errored.clone());
                    Ok(HashMap::default())
                },
                &Library::default(),
                refusing,
            )
            .expect("the compile runs");

            assert_eq!(checked, Some(HashSet::from_iter([digits])));
        }
    }

    #[test]
    fn a_failed_law_check_reports_itself_as_the_law_check() {
        let database = lawful_project();
        let mut service = analyzed(&database);

        let error = fresh(
            &mut service,
            empty_stamp,
            |_, _, _| Err(std::io::Error::other("the law checker failed with exit status: 1")),
            &Library::default(),
            |issues| issues,
        )
        .expect_err("the law check failed");

        assert_eq!(error.to_string(), "The laws could not be checked: the law checker failed with exit status: 1.");
    }

    /// A project whose `Report` reads what the headers of `Invoice`, `Taxable` and `Status` say they inherit, and whose
    /// `Notice` reads the effects the `extern` declaration of `Mailer` gives it.
    fn headers() -> Vec<(&'static str, String)> {
        vec![
            ("app/Shop/Document.sharp", "namespace App.Shop;\n\npublic class Document\n{\n    public int pages()\n    {\n        return 1;\n    }\n}\n".to_string()),
            ("app/Shop/Record.sharp", "namespace App.Shop;\n\npublic class Record\n{\n    public int rows()\n    {\n        return 2;\n    }\n}\n".to_string()),
            ("app/Shop/Payable.sharp", "namespace App.Shop;\n\npublic interface Payable\n{\n    int amount();\n}\n".to_string()),
            ("app/Shop/Taxable.sharp", "namespace App.Shop;\n\npublic interface Taxable : Payable\n{\n}\n".to_string()),
            ("app/Shop/Invoice.sharp", "namespace App.Shop;\n\npublic class Invoice : Document, Payable\n{\n    public int amount()\n    {\n        return 5;\n    }\n}\n".to_string()),
            ("app/Shop/Status.sharp", "namespace App.Shop;\n\npublic enum Status : Payable\n{\n    case Open;\n\n    public int amount() => 1;\n}\n".to_string()),
            ("app/Shop/Report.sharp", "namespace App.Shop;\n\npublic class Report\n{\n    public int pages(Invoice invoice)\n    {\n        return invoice.pages();\n    }\n\n    public int settle(Invoice invoice)\n    {\n        return this.pay(invoice);\n    }\n\n    public int tax(Taxable taxable)\n    {\n        return taxable.amount();\n    }\n\n    public int due()\n    {\n        return this.pay(Status.Open);\n    }\n\n    private int pay(Payable payable)\n    {\n        return payable.amount();\n    }\n}\n".to_string()),
            ("app/Lib/Mailer.php", "<?php\n\nnamespace Mail;\n\nfinal class Mailer\n{\n    public static function subject(string $text): string\n    {\n        return $text;\n    }\n}\n".to_string()),
            ("app/Stubs/Mail.sharp", "namespace App.Stubs;\n\nimport Mail.Mailer;\n\nextern Mailer uses none;\n".to_string()),
            ("app/Shop/Notice.sharp", "namespace App.Shop;\n\nimport Mail.Mailer;\n\npublic class Notice\n{\n    public Notice(private string name) { }\n\n    public string text => Mailer.subject(this.name);\n\n    law titled(Notice notice) => notice.text != \"\";\n}\n".to_string()),
            ("app/Shop/Rates.sharp", "namespace App.Shop;\n\npublic interface Rates\n{\n    int rate(int id);\n}\n".to_string()),
            ("app/Shop/Quote.sharp", "namespace App.Shop;\n\npublic class Quote\n{\n    public Quote(private Rates rates) { }\n\n    public int price => this.rates.rate(1);\n\n    law priced(Quote quote) => quote.price > 0;\n}\n".to_string()),
            ("app/Shop/Payments.sharp", "namespace App.Shop;\n\npublic class Payments\n{\n    public int charge(int cents) => cents;\n}\n".to_string()),
            ("app/Shop/Checkout.sharp", "namespace App.Shop;\n\npublic class Checkout\n{\n    public Checkout(private Payments payments) { }\n\n    public int total => this.payments.charge(100);\n\n    law totaled(Checkout checkout) => checkout.total > 0;\n}\n".to_string()),
            ("app/Shop/Base.sharp", "namespace App.Shop;\n\npublic abstract class Base\n{\n    public int size() => 1;\n}\n".to_string()),
            ("app/Shop/Kept.sharp", "namespace App.Shop;\n\npublic class Kept : Base\n{\n}\n".to_string()),
            ("app/Shop/Shelf.sharp", "namespace App.Shop;\n\npublic class Shelf\n{\n    public Shelf(private Kept kept) { }\n\n    public int count => this.kept.size();\n\n    law counted(Shelf shelf) => shelf.count > 0;\n}\n".to_string()),
        ]
    }

    /// The key of each accepted file's compiled file, and the messages of each refused file.
    fn outcomes(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<&str, Result<[u8; 16], Vec<String>>> {
        compiled
            .iter()
            .map(|(name, compilation)| {
                let outcome = match compilation {
                    Compilation::Accepted(bytes) => Ok(compiled_key(bytes)),
                    Compilation::Refused(issues) => Err(messages(issues)),
                    Compilation::Kept => panic!("{name} was kept unread"),
                };
                (name.as_str(), outcome)
            })
            .collect()
    }

    #[test]
    fn a_compile_after_an_edit_to_a_header_or_an_extern_matches_a_clean_compile() {
        let base = shop_project(&headers());

        for (edited_file, from, to) in [
            ("app/Shop/Invoice.sharp", "Invoice : Document,", "Invoice : Record,"),
            ("app/Shop/Invoice.sharp", "Document, Payable", "Document"),
            ("app/Shop/Taxable.sharp", "Taxable : Payable", "Taxable"),
            ("app/Shop/Status.sharp", "Status : Payable", "Status"),
            ("app/Stubs/Mail.sharp", "extern Mailer uses none;", "extern Mailer uses Http;"),
            ("app/Shop/Rates.sharp", "int rate(int id);", "int rate(int id) uses Http;"),
            ("app/Shop/Payments.sharp", "public class Payments", "public effect abstract class Payments"),
            ("app/Shop/Base.sharp", "public abstract class Base", "public abstract effect class Base"),
        ] {
            let mut files = headers();
            let (_, contents) =
                files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
            assert!(contents.contains(from), "{edited_file} holds `{from}`");
            *contents = contents.replace(from, to);
            let edited = shop_project(&files);

            let mut warm = analyzed(&base);
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm = compile(&mut warm, empty_stamp);
            let clean = compile(&mut analyzed(&edited), empty_stamp);

            assert!(
                outcomes(&clean).iter().any(|(name, outcome)| *name != edited_file && outcome.is_err()),
                "`{to}` refuses a file that reads {edited_file}: {:#?}",
                outcomes(&clean)
            );
            assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
        }
    }

    /// A project whose `Shelf` and `Orders` read the bounds of the type parameters of `Box`, `Source` and `Tools.same`,
    /// and whose `Reader` reads the variance of `Feed`'s and the count of `Pair`'s.
    fn bounds() -> Vec<(&'static str, String)> {
        vec![
            ("app/Shop/Entity.sharp", "namespace App.Shop;\n\npublic abstract class Entity\n{\n}\n".to_string()),
            ("app/Shop/Order.sharp", "namespace App.Shop;\n\npublic class Order : Entity\n{\n}\n".to_string()),
            ("app/Shop/Customer.sharp", "namespace App.Shop;\n\npublic class Customer\n{\n}\n".to_string()),
            ("app/Shop/Box.sharp", "namespace App.Shop;\n\npublic class Box<TItem : Entity>\n{\n    public Box() { }\n}\n".to_string()),
            ("app/Shop/Source.sharp", "namespace App.Shop;\n\npublic interface Source<TItem : Entity>\n{\n    TItem? first();\n}\n".to_string()),
            ("app/Shop/Tools.sharp", "namespace App.Shop;\n\npublic class Tools\n{\n    public static T same<T : Entity>(T value) => value;\n}\n".to_string()),
            ("app/Shop/Shelf.sharp", "namespace App.Shop;\n\npublic class Shelf\n{\n    public Box<Order> box() => new Box<Order>();\n\n    public Order same(Order order) => Tools.same(order);\n}\n".to_string()),
            ("app/Shop/Orders.sharp", "namespace App.Shop;\n\npublic class Orders : Source<Order>\n{\n    public Order? first() => null;\n}\n".to_string()),
            ("app/Shop/Feed.sharp", "namespace App.Shop;\n\npublic interface Feed<out TItem : Entity>\n{\n    TItem? next();\n}\n".to_string()),
            ("app/Shop/Pair.sharp", "namespace App.Shop;\n\npublic class Pair<TFirst>\n{\n    public Pair() { }\n}\n".to_string()),
            ("app/Shop/Reader.sharp", "namespace App.Shop;\n\npublic class Reader\n{\n    public Entity? read(Feed<Entity> feed) => feed.next();\n\n    public Entity? orders(Feed<Order> feed) => this.read(feed);\n\n    public Pair<Order> pair() => new Pair<Order>();\n}\n".to_string()),
        ]
    }

    #[test]
    fn a_compile_after_an_edit_to_a_type_parameter_list_matches_a_clean_compile() {
        let base = shop_project(&bounds());

        for (edited_file, from, to) in [
            ("app/Shop/Box.sharp", "<TItem : Entity>", "<TItem : Customer>"),
            ("app/Shop/Source.sharp", "<TItem : Entity>", "<TItem : Customer>"),
            ("app/Shop/Tools.sharp", "<T : Entity>", "<T : Customer>"),
            ("app/Shop/Feed.sharp", "<out TItem : Entity>", "<TItem : Entity>"),
            ("app/Shop/Pair.sharp", "<TFirst>", "<TFirst, TSecond>"),
        ] {
            let mut files = bounds();
            let (_, contents) =
                files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
            assert!(contents.contains(from), "{edited_file} holds `{from}`");
            *contents = contents.replace(from, to);
            let edited = shop_project(&files);

            let mut warm = analyzed(&base);
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm = compile(&mut warm, empty_stamp);
            let clean = compile(&mut analyzed(&edited), empty_stamp);

            assert!(
                outcomes(&clean).iter().any(|(name, outcome)| *name != edited_file && outcome.is_err()),
                "`{to}` refuses a file that reads {edited_file}: {:#?}",
                outcomes(&clean)
            );
            assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
        }
    }

    /// A project whose `Report` reads a library's constant through its namespace, `Pdf.DEFAULT_DPI`, and a constant the
    /// library declares in PHP's root namespace beside its classes, `Pdf.APP_VERSION`, spec section 23, each declared in
    /// a plain PHP file of the project.
    fn constants() -> Vec<(&'static str, String)> {
        vec![
            (
                "lib/Pdf.php",
                "<?php\n\nnamespace Vendor\\Pdf;\n\nconst DEFAULT_DPI = 300;\n\nfinal class Document\n{\n}\n".to_string(),
            ),
            ("lib/version.php", "<?php\n\nconst APP_VERSION = 3;\n".to_string()),
            (
                "app/Shop/Externs.sharp",
                "namespace App.Shop;\n\nimport Vendor.Pdf;\n\nextern namespace Pdf for APP_VERSION;\n".to_string(),
            ),
            ("app/Shop/Report.sharp", "namespace App.Shop;\n\nimport Vendor.Pdf;\n\npublic class Report\n{\n    public int dpi() => Pdf.DEFAULT_DPI;\n\n    public int version() => Pdf.APP_VERSION;\n}\n".to_string()),
        ]
    }

    /// A read of a constant through its namespace lists the file that declares it as an input, as a call of a
    /// function through its namespace does, so the engine refuses the compiled file once that file changes.
    #[test]
    fn a_read_of_a_constant_through_its_namespace_lists_the_file_that_declares_it_as_an_input() {
        let database = shop_project(&constants());

        let compiled = compile(&mut analyzed(&database), empty_stamp);

        assert_eq!(
            input_paths(accepted(&compiled, "app/Shop/Report.sharp")),
            ["app/Module.sharp", "app/Shop/Module.sharp", "app/Shop/Report.sharp", "lib/Pdf.php", "lib/version.php"]
        );
    }

    /// Deleting a constant a file reads through its namespace, or changing its value's type, refuses that file, and a
    /// compile after the edit refuses it as a clean compile does.
    #[test]
    fn a_compile_after_an_edit_to_a_constant_read_through_its_namespace_matches_a_clean_compile() {
        let base = shop_project(&constants());

        for (edited_file, from, to) in [
            ("lib/Pdf.php", "const DEFAULT_DPI = 300;\n", ""),
            ("lib/Pdf.php", "DEFAULT_DPI = 300;", "DEFAULT_DPI = \"300\";"),
            ("lib/version.php", "const APP_VERSION = 3;\n", ""),
            ("lib/version.php", "APP_VERSION = 3;", "APP_VERSION = \"3\";"),
        ] {
            let mut files = constants();
            let (_, contents) =
                files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
            assert!(contents.contains(from), "{edited_file} holds `{from}`");
            *contents = contents.replace(from, to);
            let edited = shop_project(&files);

            let mut warm = analyzed(&base);
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm = compile(&mut warm, empty_stamp);
            let clean = compile(&mut analyzed(&edited), empty_stamp);

            assert!(
                outcomes(&clean)["app/Shop/Report.sharp"].is_err(),
                "`{to}` refuses Report: {:#?}",
                outcomes(&clean)
            );
            assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
        }
    }

    /// A `uses` that names no effect is refused with the effects its file can name. A class elsewhere that becomes
    /// an effect class, in the file's namespace or in another, gives the same message after the edit as a clean compile
    /// does.
    #[test]
    fn a_uses_refusal_after_another_class_becomes_an_effect_class_matches_a_clean_compile() {
        let files = || {
            vec![
                (
                    "app/Shop/Gateway.sharp",
                    "namespace App.Shop;\n\npublic interface Gateway\n{\n    int charge(int cents) uses Payments;\n}\n"
                        .to_string(),
                ),
                ("app/Shop/Payments.sharp", "namespace App.Shop;\n\npublic class Payments\n{\n}\n".to_string()),
                ("app/Shop/Base.sharp", "namespace App.Shop;\n\npublic abstract class Base\n{\n}\n".to_string()),
                ("app/Vault/Vault.sharp", "namespace App.Vault;\n\npublic class Vault\n{\n}\n".to_string()),
            ]
        };
        let base = shop_project(&files());

        for (edited_file, from, to) in [
            ("app/Shop/Base.sharp", "public abstract class Base", "public abstract effect class Base"),
            ("app/Vault/Vault.sharp", "public class Vault", "public effect abstract class Vault"),
        ] {
            let mut edited_files = files();
            let (_, contents) =
                edited_files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
            *contents = contents.replace(from, to);
            let edited = shop_project(&edited_files);

            let mut warm = analyzed(&base);
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm = compile(&mut warm, empty_stamp);
            let clean = compile(&mut analyzed(&edited), empty_stamp);

            assert!(outcomes(&clean)["app/Shop/Gateway.sharp"].is_err(), "{:#?}", outcomes(&clean));
            assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
        }
    }

    /// Each spec section 23 refusal of `service`, as `file: message`.
    fn named_like_a_namespace(service: &IncrementalAnalysisService) -> Vec<String> {
        let mut refusals: Vec<String> = service
            .collect_all_issues()
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("name-already-in-use"))
            .map(|issue| {
                let file = service.database().get(&issue.primary_span().expect("a primary span").file_id);
                format!("{}: {}", String::from_utf8_lossy(&file.expect("the file exists").name), issue.message)
            })
            .collect();
        refusals.sort_unstable();
        refusals
    }

    /// Spec section 23 refuses `Store` while a PHP# class sits in the namespace `App.Tenant.Store`, so a file added to
    /// or removed from `app/Tenant/Store/` changes whether the unchanged file of `Store` is refused, in a one-off compile
    /// and under `mago analyze --watch`, which analyzes with `diff`. In the last row the namespace already holds a plain
    /// PHP class, and only the PHP# file added to it refuses the plain PHP `Store`.
    #[test]
    fn a_compile_after_the_folder_named_like_a_class_gains_or_loses_a_class_matches_a_clean_compile() {
        let store = ("app/Tenant/Store.sharp", "namespace App.Tenant;\n\npublic class Store\n{\n}\n".to_string());
        let receipts = (
            "app/Tenant/Store/Receipts.sharp",
            "namespace App.Tenant.Store;\n\npublic class Receipts\n{\n}\n".to_string(),
        );
        let php_store = ("app/Tenant/Store.php", "<?php\n\nnamespace App\\Tenant;\n\nclass Store\n{\n}\n".to_string());
        let php_order =
            ("app/Tenant/Store/Order.php", "<?php\n\nnamespace App\\Tenant\\Store;\n\nclass Order\n{\n}\n".to_string());
        let alone = vec![store.clone()];
        let beside = vec![store, receipts.clone()];
        let php = vec![php_store.clone(), php_order.clone()];
        let receipts_alone = vec![php_order.clone(), receipts.clone()];
        let php_beside = vec![php_store, php_order, receipts];
        let refused = "app/Tenant/Store.sharp: `App.Tenant.Store` is both a class and a namespace: rename the class or the folder.";
        let php_refused = "app/Tenant/Store.php: `App\\Tenant\\Store` is both a class and a namespace: rename the class or the folder.";
        let sharp_refused = "app/Tenant/Store/Receipts.sharp: `App.Tenant.Store` is both a plain PHP class and a namespace: rename the class or the folder.";

        for diff in [false, true] {
            for (before, after, expected) in [
                (&alone, &beside, vec![refused]),
                (&beside, &alone, vec![]),
                (&php, &php_beside, vec![php_refused, sharp_refused]),
                (&receipts_alone, &php_beside, vec![php_refused, sharp_refused]),
                (&php_beside, &receipts_alone, vec![]),
            ] {
                let (base, edited) = (shop_project(before), shop_project(after));

                let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                compile(&mut warm, empty_stamp);
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                let warm_compiled = compile(&mut warm, empty_stamp);
                let mut clean = analyzed(&edited);
                let clean_compiled = compile(&mut clean, empty_stamp);

                let names =
                    |files: &[(&str, String)]| files.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
                let row = format!("diff {diff}: {} to {}", names(before), names(after));
                assert_eq!(named_like_a_namespace(&clean), expected, "{row}");
                assert_eq!(named_like_a_namespace(&warm), expected, "{row}");
                assert_eq!(outcomes(&warm_compiled), outcomes(&clean_compiled), "{row}");
            }
        }
    }

    /// Spec section 20.1: a `match` over a sealed interface handles each class of its namespace that implements it, so a
    /// file added to or removed from that namespace changes whether the unchanged file of the `match` is refused, in a
    /// one-off compile and under `mago analyze --watch`, which analyzes with `diff`.
    #[test]
    fn a_compile_after_a_sealed_interface_gains_or_loses_an_implementer_matches_a_clean_compile() {
        let implementer = |name: &str| {
            (
                if name == "Popup" { "app/PopupInteraction.sharp" } else { "app/ScrollInteraction.sharp" },
                format!(
                    "namespace App;\n\npublic class {name}Interaction : Interaction\n{{\n    public string name() => \"{name}\";\n}}\n"
                ),
            )
        };
        let interaction = (
            "app/Interaction.sharp",
            "namespace App;\n\npublic sealed interface Interaction\n{\n    string name();\n}\n".to_string(),
        );
        let shop = (
            "app/Shop.sharp",
            "namespace App;\n\npublic class Shop\n{\n    public string run(Interaction interaction) => match (interaction) {\n        PopupInteraction popup => popup.name(),\n    };\n}\n"
                .to_string(),
        );
        let popup_only = vec![interaction.clone(), shop.clone(), implementer("Popup")];
        let both = vec![interaction, shop, implementer("Popup"), implementer("Scroll")];

        for diff in [false, true] {
            for (before, after, refused) in [(&popup_only, &both, true), (&both, &popup_only, false)] {
                let (base, edited) = (shop_project(before), shop_project(after));

                let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                compile(&mut warm, empty_stamp);
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                let warm = compile(&mut warm, empty_stamp);
                let clean = compile(&mut analyzed(&edited), empty_stamp);

                let row = format!("diff {diff}: {} to {} files", before.len(), after.len());
                let shop_refusal = match &clean["app/Shop.sharp"] {
                    Compilation::Refused(issues) => messages(issues),
                    Compilation::Accepted(_) | Compilation::Kept => Vec::new(),
                };
                let expected: Vec<String> =
                    if refused { vec!["This `match` misses `ScrollInteraction`.".to_string()] } else { Vec::new() };
                assert_eq!(shop_refusal, expected, "{row}");
                assert_eq!(outcomes(&warm), outcomes(&clean), "{row}");
            }
        }
    }

    /// Each spec section 26 refusal of `service`, as `file: message`.
    fn hidden_members(service: &IncrementalAnalysisService) -> Vec<String> {
        let mut refusals: Vec<String> = service
            .collect_all_issues()
            .iter()
            .filter(|issue| issue.message.ends_with("so this extension member never runs."))
            .map(|issue| {
                let file = service.database().get(&issue.primary_span().expect("a primary span").file_id);
                format!("{}: {}", String::from_utf8_lossy(&file.expect("the file exists").name), issue.message)
            })
            .collect();
        refusals.sort_unstable();
        refusals
    }

    const WALLET: &str = "<?php\n\nnamespace Lib;\n\nclass Wallet\n{\n    public int $balance = 0;\n}\n";
    const WALLET_EXTENSIONS: &str = "namespace App.Wallets;\n\nimport Lib.Wallet;\n\npublic static class WalletExtensions\n{\n    extension(Wallet wallet)\n    {\n        public int total() => wallet.balance + 1;\n    }\n}\n";
    const WALLET_REPORT: &str = "namespace App;\n\nimport App.Wallets.WalletExtensions;\nimport Lib.Purse;\n\npublic class Report\n{\n    public int of(Purse purse)\n    {\n        return purse.wallet().total();\n    }\n}\n";

    /// Spec section 26: an imported class's extensions apply to the whole file, so a file reads each class it imports
    /// though it names none of its members, and compiles again when the class gains an extension member.
    #[test]
    fn a_file_reads_each_class_it_imports() {
        let reader = "namespace App;\n\nimport App.Wallets.WalletExtensions;\n\npublic class Reader\n{\n    public int one() => 1;\n}\n";
        let files = |extensions: &str| {
            vec![
                ("lib/Wallet.php", WALLET.to_string()),
                ("app/Wallets/WalletExtensions.sharp", extensions.to_string()),
                ("app/Reader.sharp", reader.to_string()),
            ]
        };
        let gained =
            WALLET_EXTENSIONS.replace("public int total()", "public int count() => 0;\n\n        public int total()");

        let before = compile(&mut analyzed(&shop_project(&files(WALLET_EXTENSIONS))), empty_stamp);
        let after = compile(&mut analyzed(&shop_project(&files(&gained))), empty_stamp);

        let reader = accepted(&before, "app/Reader.sharp");
        assert!(
            input_paths(reader).contains(&"app/Wallets/WalletExtensions.sharp".to_string()),
            "{:?}",
            input_paths(reader)
        );
        assert_ne!(compiled_key(reader), compiled_key(accepted(&after, "app/Reader.sharp")));
    }

    /// Spec section 26 refuses an extension member named like a real member its receiver's class declares or
    /// inherits, so a member of that name joining or leaving that class, or a class above it, changes whether the
    /// unchanged file of the extension is refused, and gives the unchanged file that calls the member a new key, though
    /// it reaches the wallet through `Purse.wallet()` and never names `Wallet`. A class below the receiver's competes
    /// with no extension, so its member changes neither. Each row edits only a PHP file. The refusals match a clean
    /// analysis in a one-off compile and under `mago analyze --watch`, which analyzes with `diff` and never compiles,
    /// and each compiled file matches a clean compile after its header.
    #[test]
    fn a_compile_after_a_class_an_extension_receiver_is_gains_or_loses_its_member_matches_a_clean_compile() {
        let wallets = |wallet: &str, family: &str| {
            vec![
                ("lib/Wallet.php", wallet.to_string()),
                ("lib/Family.php", format!("<?php\n\nnamespace Lib;\n\n{family}")),
                (
                    "lib/Purse.php",
                    "<?php\n\nnamespace Lib;\n\nclass Purse\n{\n    public function wallet(): Wallet\n    {\n        return new Wallet();\n    }\n}\n".to_string(),
                ),
                ("app/Wallets/WalletExtensions.sharp", WALLET_EXTENSIONS.to_string()),
                ("app/Report.sharp", WALLET_REPORT.to_string()),
                (
                    "app/Stubs/Lib.sharp",
                    "namespace App.Stubs;\n\nimport Lib.Base;\nimport Lib.Purse;\nimport Lib.Wallet;\n\nextern Base uses none;\nextern Purse uses none;\nextern Wallet uses none;\n".to_string(),
                ),
            ]
        };
        let total = "\n{\n    public function total(): int\n    {\n        return 9;\n    }\n}\n";
        let plain = "class Base\n{\n}\n\nclass Audited extends Wallet\n{\n}\n";
        let below = format!("class Base\n{{\n}}\n\nclass Audited extends Wallet{total}");
        let above = format!("class Base{total}\nclass Audited extends Wallet\n{{\n}}\n");
        let wallet = WALLET.replace("class Wallet", "class Wallet extends Base");
        let method = wallet.replace(
            "public int $balance = 0;",
            "public int $balance = 0;\n\n    public function total(): int\n    {\n        return 9;\n    }",
        );
        let docblock = wallet.replace("class Wallet", "/** @method int total() */\nclass Wallet");

        // Each row: the files without the member, the files with it, and the refusal the member brings, if any.
        let rows = [
            (wallets(&wallet, plain), wallets(&method, plain), Some("`Wallet`")),
            (wallets(&wallet, plain), wallets(&docblock, plain), Some("`Wallet`")),
            (wallets(&wallet, plain), wallets(&wallet, &above), Some("`Wallet`")),
            (wallets(&wallet, plain), wallets(&wallet, &below), None),
        ];

        for (without, with, member) in &rows {
            for (before, after) in [(without, with), (with, without)] {
                let (base, edited) = (shop_project(before), shop_project(after));
                let row = format!("{member:?} {}", if after == with { "added" } else { "removed" });
                let expected: Vec<String> = member
                    .filter(|_| after == with)
                    .map(|class| {
                        format!(
                            "app/Wallets/WalletExtensions.sharp: {class} already declares `total()`, so this extension member never runs."
                        )
                    })
                    .into_iter()
                    .collect();

                for diff in [false, true] {
                    let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                    warm.update_database(edited.read_only());
                    warm.analyze_incremental(None).expect("the warm path runs");
                    assert_eq!(hidden_members(&warm), expected, "diff {diff}: {row}");
                }

                let mut warm = analyzed(&base);
                let base_compiled = compile(&mut warm, empty_stamp);
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                let warm_compiled = compile(&mut warm, empty_stamp);
                let mut clean = analyzed(&edited);
                let clean_compiled = compile(&mut clean, empty_stamp);

                assert_eq!(hidden_members(&clean), expected, "{row}");
                assert_eq!(
                    compiled_key(accepted(&base_compiled, "app/Report.sharp"))
                        != compiled_key(accepted(&clean_compiled, "app/Report.sharp")),
                    member.is_some(),
                    "{row}: the caller compiles again only when the member competes"
                );
                assert_eq!(bodies(&warm_compiled), bodies(&clean_compiled), "{row}");
            }
        }
    }

    /// The bytes after the header of each accepted file's compiled file, and the messages of each refused file. A warm
    /// key can differ from a clean one while these match: incremental analysis keeps the references a method it
    /// analyzes again made before, so a warm compile reads members a clean one does not, and compiles its file again
    /// once more than it needs to.
    fn bodies(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<&str, Result<&[u8], Vec<String>>> {
        compiled
            .iter()
            .map(|(name, compilation)| {
                let outcome = match compilation {
                    Compilation::Accepted(bytes) => Ok(&bytes[104..]),
                    Compilation::Refused(issues) => Err(messages(issues)),
                    Compilation::Kept => panic!("{name} was kept unread"),
                };
                (name.as_str(), outcome)
            })
            .collect()
    }

    const SHAPE: &str =
        "namespace App;\n\npublic class Shape\n{\n    public int size(Random random) => Random.size();\n}\n";
    const RANDOM: &str = "namespace App;\n\npublic class Random\n{\n    public static int size() => 1;\n}\n";

    /// Spec section 23: a class of the file's namespace wins over the class `Sharp` imports by default, so the unchanged
    /// `Shape`, whose bare `Random` meant the missing `Sharp.Random`, compiles once `app/App/Random.sharp` declares
    /// `App.Random`, and is refused again once it is removed, in a one-off compile and under `mago analyze --watch`. An
    /// edit to `Shape` itself keeps its bare `Random` naming `App.Random`.
    #[test]
    fn a_compile_after_the_namespace_gains_or_loses_a_class_named_like_a_default_class_matches_a_clean_compile() {
        let alone = vec![("app/App/Shape.sharp", SHAPE.to_string())];
        let beside = vec![("app/App/Shape.sharp", SHAPE.to_string()), ("app/App/Random.sharp", RANDOM.to_string())];
        let edited_shape = SHAPE.replace(
            "Random.size();\n",
            "Random.size();\n\n    public int twice(Random random) => this.size(random) * 2;\n",
        );
        let shape_edited = vec![("app/App/Shape.sharp", edited_shape), ("app/App/Random.sharp", RANDOM.to_string())];

        for diff in [false, true] {
            for (name, before, after, accepted) in [
                ("Random added", &alone, &beside, true),
                ("Random removed", &beside, &alone, false),
                ("Shape edited", &beside, &shape_edited, true),
            ] {
                let (base, edited) = (shop_project(before), shop_project(after));

                let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                compile(&mut warm, empty_stamp);
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                let warm_compiled = compile(&mut warm, empty_stamp);
                let clean_compiled = compile(&mut analyzed(&edited), empty_stamp);

                let row = format!("diff {diff}: {name}");
                assert_eq!(outcomes(&clean_compiled)["app/App/Shape.sharp"].is_ok(), accepted, "{row}");
                assert_eq!(outcomes(&warm_compiled), outcomes(&clean_compiled), "{row}");
            }
        }
    }

    /// Spec section 23: an analysis given another's scans compiles as a clean analysis of its own files. A host's stub
    /// that declares the plain PHP `App\Random`, which only the second analysis holds, wins over the default
    /// `Sharp.Random` that `Shape`'s bare `Random` names in the first, so the second refuses `Shape` for the stub's
    /// class, which no `extern` line declares. A file edited between the two analyses compiles as edited: `Counter`'s
    /// new `two` calls its new `three`, which the first analysis's scan of `Counter` doesn't declare.
    #[test]
    fn an_analysis_given_another_analysis_scans_compiles_as_a_clean_analysis_of_its_own_files() {
        const STUB: &str = "<?php\n\nnamespace App;\n\nclass Random\n{\n    public static function size(): int\n    {\n        return 1;\n    }\n}\n";
        const COUNTER: &str = "namespace App;\n\npublic class Counter\n{\n    public int one() => 1;\n}\n";
        const EDITED_COUNTER: &str = "namespace App;\n\npublic class Counter\n{\n    public int one() => 1;\n\n    public int two() => this.three();\n\n    public int three() => 3;\n}\n";
        let shape = [("app/App/Shape.sharp", SHAPE)];
        let mut with_stub = project(&shape);
        with_stub.add(File::new(
            Cow::Borrowed(b"stubs/Random.php"),
            FileType::External,
            None,
            Cow::Borrowed(STUB.as_bytes()),
        ));

        for (name, checked, first, first_refusal, second, second_refusal) in [
            (
                "a host's stub declares App\\Random",
                "app/App/Shape.sharp",
                project(&shape),
                vec![
                    "Cannot find type `Sharp.Random`.",
                    "`Random` names no class, and no namespace this file imports.",
                ],
                with_stub,
                vec!["`Random` has no `extern` line."],
            ),
            (
                "Counter edited",
                "app/App/Counter.sharp",
                project(&[("app/App/Counter.sharp", COUNTER)]),
                vec![],
                project(&[("app/App/Counter.sharp", EDITED_COUNTER)]),
                vec![],
            ),
        ] {
            let refusal = |compiled: &BTreeMap<String, Compilation>| {
                outcomes(compiled)[checked].clone().err().unwrap_or_default()
            };
            let service = |database: &Database<'static>| {
                IncrementalAnalysisService::new(
                    database.read_only(),
                    prelude,
                    Settings::default(),
                    ParserSettings::default(),
                    Arc::clone(&PLUGIN_REGISTRY),
                )
            };
            let mut first = service(&first).keeping_scans();
            first.analyze().expect("the first analysis runs");
            let mut given = service(&second).with_scans(first.take_scans());
            given.analyze().expect("the analysis given the first one's scans runs");

            assert_eq!(refusal(&compile(&mut first, empty_stamp)), first_refusal, "{name}: the first analysis");
            let given_compiled = compile(&mut given, empty_stamp);
            let clean_compiled = compile(&mut analyzed(&second), empty_stamp);
            assert_eq!(refusal(&clean_compiled), second_refusal, "{name}: a clean analysis of the second's files");
            assert_eq!(outcomes(&given_compiled), outcomes(&clean_compiled), "{name}");
        }
    }

    /// Spec section 26: an extension of the file's namespace shadows the standard library's of the same name that fits
    /// the same receiver, so the unchanged `Report`, whose `name.shout()` ran `Sharp.Text.Words`'s and returned its
    /// `string`, is refused once `app/App/Loud.sharp` declares `App.Loud`'s `int` one on `string`, and compiles again
    /// once it is removed or takes an `int`, in a one-off compile and under `mago analyze --watch`.
    #[test]
    fn a_compile_after_the_namespace_gains_or_loses_an_extension_that_shadows_a_default_one_matches_a_clean_compile() {
        let words = "namespace Sharp.Text;\n\npublic static class Words\n{\n    extension(string text)\n    {\n        public string shout() => text;\n    }\n}\n";
        let loud = |receiver: &str| {
            format!(
                "namespace App;\n\npublic static class Loud\n{{\n    extension({receiver} text)\n    {{\n        public int shout() => 1;\n    }}\n}}\n"
            )
        };
        let report =
            "namespace App;\n\npublic class Report\n{\n    public string text(string name) => name.shout();\n}\n";
        let alone = vec![
            ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/Words.sharp", words.to_string()),
            ("app/App/Report.sharp", report.to_string()),
        ];
        let beside = |receiver: &str| {
            let mut files = alone.clone();
            files.push(("app/App/Loud.sharp", loud(receiver)));
            files
        };
        let (on_string, on_int) = (beside("string"), beside("int"));

        for diff in [false, true] {
            for (name, before, after, accepted) in [
                ("Loud added", &alone, &on_string, false),
                ("Loud removed", &on_string, &alone, true),
                ("Loud's receiver became string", &on_int, &on_string, false),
                ("Loud's receiver became int", &on_string, &on_int, true),
            ] {
                let (base, edited) = (shop_project(before), shop_project(after));

                let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                compile(&mut warm, empty_stamp);
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                let warm_compiled = compile(&mut warm, empty_stamp);
                let clean_compiled = compile(&mut analyzed(&edited), empty_stamp);

                let row = format!("diff {diff}: {name}");
                assert_eq!(outcomes(&clean_compiled)["app/App/Report.sharp"].is_ok(), accepted, "{row}");
                assert_eq!(outcomes(&warm_compiled), outcomes(&clean_compiled), "{row}");
            }
        }

        let mut edited = on_int.clone();
        edited[2].1 = edited[2].1.replace("=> 1;", "=> 2;");
        let mut warm = analyzed(&shop_project(&on_int));
        warm.update_database(shop_project(&edited).read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        assert_eq!(
            warm.analyzed_files,
            HashSet::from_iter([FileId::new(b"app/App/Loud.sharp")]),
            "an edit to a member's body analyzes only its own file"
        );
    }

    /// An editor analyzes one file against the classes of its namespace too, so `Shape`'s bare `Random` is `App.Random`.
    #[test]
    fn one_file_analyzed_alone_names_the_class_of_its_namespace() {
        let database = project(&[("app/App/Shape.sharp", SHAPE), ("app/App/Random.sharp", RANDOM)]);
        let service = analyzed(&database);
        let shape = FileId::new(b"app/App/Shape.sharp");

        assert_eq!(messages(&service.analyze_file(shape)), Vec::<String>::new());
        assert_eq!(
            messages(&service.analyze_file_with_artifacts(shape).expect("the file exists").0),
            Vec::<String>::new()
        );
    }

    /// Spec section 23: once `App.Position` and `App.Environment` take the short names, a file reaches the standard
    /// classes through an aliased import, and compiles.
    #[test]
    fn a_standard_class_its_namespace_shadows_compiles_through_an_aliased_import() {
        let position =
            "namespace App;\n\npublic class Position\n{\n    public Position(public string title { get; }) { }\n}\n";
        let environment = "namespace App;\n\npublic class Environment\n{\n    public int level() => 1;\n}\n";
        let fixed = "namespace App;\n\nimport Sharp.System.Environment as SharpEnvironment;\nimport Sharp.Position as SharpPosition;\n\npublic class Fixed\n{\n    public string here() => SharpPosition.current().directory;\n\n    public string file() => SharpPosition.current().file;\n\n    public int line() => SharpPosition.current().line;\n\n    public string caller() => SharpPosition.current().function;\n\n    public string folder(SharpEnvironment environment) => environment.currentDirectory();\n\n    public string title(Position position) => position.title;\n\n    public int level(Environment environment) => environment.level();\n}\n";
        let database = project(&[
            ENVIRONMENT,
            ("app/App/Position.sharp", position),
            ("app/App/Environment.sharp", environment),
            ("app/App/Fixed.sharp", fixed),
        ]);
        let mut service = analyzed(&database);

        assert_eq!(messages(&service.analyze_file(FileId::new(b"app/App/Fixed.sharp"))), Vec::<String>::new());
        let compiled = compile(&mut service, empty_stamp);
        let fixed = &outcomes(&compiled)["app/App/Fixed.sharp"];
        assert!(fixed.is_ok(), "the aliased imports compile: {fixed:?}");
    }

    /// Only a class named like a default class changes what a bare name means, so adding another class to `App`
    /// analyzes only its own file under `mago analyze --watch`.
    #[test]
    fn a_class_named_like_no_default_class_leaves_the_other_files_of_its_namespace_unanalyzed() {
        let base = project(&[("app/App/Shape.sharp", SHAPE)]);
        let edited = project(&[("app/App/Shape.sharp", SHAPE), ("app/App/Order.sharp", ORDER)]);

        let mut warm = analyzed(&base);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        assert_eq!(warm.analyzed_files, HashSet::from_iter([FileId::new(b"app/App/Order.sharp")]));
    }

    /// A file whose bare `Position` means `Sharp.Position` lists the files that would declare `App.Position` in its
    /// folder as inputs, stamped absent, so adding one makes its compiled file stale. A package file leaves them to
    /// `composer.lock`, as the rest of its package.
    #[test]
    fn a_default_class_name_lists_the_files_its_namespace_would_declare_it_in_as_absent_inputs() {
        let here =
            "namespace App;\n\npublic class Here\n{\n    public string folder() => Position.current().directory;\n}\n";
        let packaged = "vendor/acme/shapes/src/Here.sharp";
        let database =
            project(&[("app/App/Here.sharp", here), (packaged, &here.replace("namespace App;", "namespace Acme;"))]);

        let compiled = compile(&mut analyzed(&database), database_stamp(&database));

        assert_eq!(input_paths(accepted(&compiled, packaged)), [packaged]);

        let inputs = inputs(accepted(&compiled, "app/App/Here.sharp"));
        assert_eq!(
            inputs.iter().map(|input| String::from_utf8_lossy(&input.path)).collect::<Vec<_>>(),
            ["app/App/Here.sharp", "app/App/Module.sharp", "app/App/Position.php", "app/App/Position.sharp"]
        );
        for input in &inputs[2..4] {
            assert_eq!((input.size, input.mtime_ns, input.hash), (0, 0, [0; 16]), "{input:?} is stamped absent");
        }
    }

    /// Spec section 26 applies an extension of the file's namespace with no import, so a file whose code reaches an
    /// extension, the standard library's included, lists its folder's listing and each `.sharp` file in its folder as
    /// inputs, and nothing below it or in another language. A file that reaches no extension lists neither, and a
    /// package file leaves them to `composer.lock`. A collection's member, the standard library's, is the collection's
    /// own, which no extension of the namespace replaces, so a file that reaches only those lists neither.
    #[test]
    fn a_file_whose_code_reaches_an_extension_lists_the_sharp_files_of_its_folder_as_inputs() {
        let words = "namespace Sharp.Text;\n\npublic static class Words\n{\n    extension(string text)\n    {\n        public string shout() => text;\n    }\n}\n";
        let report =
            "namespace App;\n\npublic class Report\n{\n    public string text(string name) => name.shout();\n}\n";
        let plain = "namespace App;\n\npublic class Plain\n{\n    public string text(string name) => name;\n}\n";
        let listed = "namespace App;\n\npublic class Listed\n{\n    public int size(List<int> ids)\n    {\n        let grown = ids;\n        grown.add(1);\n        return grown.count();\n    }\n}\n";
        let packaged = "vendor/acme/shapes/src/Report.sharp";
        let database = project(&[
            (
                "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ListMembers.sharp",
                include_str!("../../../../../../composer/library/Sharp/ListMembers.sharp"),
            ),
            ("app/App/Listed.sharp", listed),
            ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/Words.sharp", words),
            ("app/App/Report.sharp", report),
            ("app/App/Plain.sharp", plain),
            ("app/App/Model.php", "<?php\n\nnamespace App;\n\nclass Model\n{\n}\n"),
            ("app/App/Deep/Inner.sharp", "namespace App.Deep;\n\npublic class Inner\n{\n}\n"),
            (packaged, &report.replace("namespace App;", "namespace Acme;")),
        ]);

        let compiled = compile(&mut analyzed(&database), database_stamp(&database));

        assert_eq!(
            input_paths(accepted(&compiled, "app/App/Report.sharp")),
            [
                "app/App/*.sharp",
                "app/App/Listed.sharp",
                "app/App/Module.sharp",
                "app/App/Plain.sharp",
                "app/App/Report.sharp"
            ]
        );
        assert_eq!(
            input_paths(accepted(&compiled, "app/App/Plain.sharp")),
            ["app/App/Module.sharp", "app/App/Plain.sharp"]
        );
        assert_eq!(
            input_paths(accepted(&compiled, "app/App/Listed.sharp")),
            ["app/App/Listed.sharp", "app/App/Module.sharp"]
        );
        assert_eq!(input_paths(accepted(&compiled, packaged)), [packaged]);
    }
}
