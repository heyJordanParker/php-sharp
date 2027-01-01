//! Compiles each `.sharp` file of the last analysis into the `.sharpc` file the engine runs.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::hash_map::Entry;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use mago_hash::HashMap;
use mago_hash::HashMapExt;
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
use mago_analyzer::effects::LibrarySummaries;
use mago_analyzer::effects::groups::SolvedGroups;
use mago_analyzer::effects::groups::SummaryName;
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
use mago_composer::autoload::Autoload;
use mago_composer::autoload::vendor_folder;
use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::markup::is_markup_name;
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
use mago_sharp_bridge::LibraryForms;
use mago_sharp_bridge::Refusal;
use mago_sharp_bridge::RuntimeTests;
use mago_sharp_bridge::Unit;
use mago_sharp_bridge::check;
use mago_sharp_bridge::function_type_fingerprint;
use mago_sharp_bridge::inline_forms;
use mago_sharp_bridge::lower;
use mago_sharp_bridge::runtime_tests;
use mago_sharp_bridge::type_text;
use mago_sharp_bridge::unit;
use mago_sharp_bridge::unit::Construction;
use mago_sharp_bridge::unit::Input;
use mago_sharp_bridge::unit::Library;
use mago_sharp_bridge::unit::NamedInput;
use mago_sharp_bridge::unit::Read;
use mago_sharp_bridge::unit::Reads;
use mago_sharp_bridge::unit::SOURCE_LISTING;
use mago_sharp_bridge::unit::encode;
use mago_sharp_bridge::unit::key;
use mago_sharp_bridge::unit::source_hash;
use mago_sharp_bridge::unit::with_inputs;
use mago_sharp_lean::KeptTranslation;
use mago_sharp_lean::Reach;
use mago_sharp_lean::Translation;
use mago_sharp_lean::translate;
use mago_syntax::dialect::Dialect;
use mago_syntax::error::PARSE_ERROR_CODE;
use mago_syntax::error::SYNTAX_ERROR_CODE;
use mago_syntax::parser::parse_file_with_settings;
use mago_tables::Encoded;
use mago_tables::Tables;
use mago_tables::project::Packages;
use mago_word::Word;
use mago_word::WordSet;
use mago_word::empty_word;
use mago_word::word;
use std::path::PathBuf;

use super::IncrementalAnalysisService;
use super::codex::LibraryCodex;
use crate::error::OrchestratorError;
use crate::service::phase::Phase;

/// The folder Composer installs packages into. `composer.lock` stands for every file in it.
const VENDOR: &[u8] = b"vendor/";

/// The input that changes whenever Composer changes `vendor/`, of every compiled file but the standard library's, which
/// stamps its own sources alone, as PHP# releases it.
const COMPOSER_LOCK: &[u8] = b"composer.lock";
/// The input a project holding a `.sharphtml` file adds to the inputs of every file, so a view joining or leaving a
/// project that had none, or has none now, builds every file's inputs again, with or without the view candidates.
const MARKUP_PRESENT: &[u8] = b"*.sharphtml";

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
    /// Its `.sharpc` file holds the bytes this compile would write: the caller vouched it is the one the last compile
    /// wrote, its key held, and it names the declarations hash and the input paths it names, so the compile neither read
    /// it nor gives its bytes.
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
    /// and gives what [`Compilation::Accepted`] holds of them, a failed write included, so no file's bytes wait on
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

/// A `.sharp` file lowered, or the errors that refused it, and its Lean translation until the laws' check takes it.
type Lowering = (Result<LoweredUnit, IssueCollection>, Option<Translation>);

/// A file a folder keeps or lowered, its compilation there, and what the next compile into the folder keeps of it.
type Made<'files, Written> = (&'files Arc<File>, Compilation<Written>, Option<Record>);

/// The errors that refuse each file of one set of lowerings, and each file's place among a compile's lowerings.
type Taken<'lowering> = (&'lowering HashMap<FileId, IssueCollection>, &'lowering HashMap<FileId, usize>);

/// The law check [`IncrementalAnalysisService::compile_ahead`] runs: none.
type NoLawCheck =
    fn(Vec<Arc<Translation>>, &Reach, &HashSet<FileId>) -> std::io::Result<HashMap<FileId, IssueCollection>>;

/// What [`IncrementalAnalysisService::compile_ahead`] lowered, which the next compile takes.
pub(super) struct Ahead {
    lowerings: Vec<Lowering>,
    errors: HashMap<FileId, IssueCollection>,
    lowered: HashMap<FileId, usize>,
    /// The fingerprint of each inline form the lowerings inlined from.
    forms: HashMap<Vec<u8>, u64>,
}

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

/// The fingerprint of each inline form a lowering may read: the forms of the standard library files a compile lowered,
/// and the forms of the library's codex, which a file's key reads only for the forms the file inlined.
struct Fingerprints<'codex> {
    own: HashMap<Vec<u8>, u64>,
    codex: Option<&'codex LibraryCodex>,
}

impl<'codex> Fingerprints<'codex> {
    /// The fingerprint of each of `forms`, by its name, with the codex's forms behind them.
    fn of(forms: &[(Vec<u8>, InlineForm)], codex: Option<&'codex LibraryCodex>) -> Self {
        Self { own: forms.iter().map(|(name, form)| (name.clone(), form.fingerprint())).collect(), codex }
    }

    /// The fingerprint of the form named `name`, or 0 when there is none.
    fn get(&self, name: &[u8]) -> u64 {
        self.own.get(name).copied().or_else(|| Some(self.codex?.form(name)?.fingerprint())).unwrap_or(0)
    }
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
    /// The text of each file of `files` for the law checker, by its name, so the next compile gives the checker that of
    /// a file whose compiled code it keeps without analyzing the file again.
    translations: BTreeMap<Vec<u8>, StoredTranslation>,
    /// The translation the library's codex holds of each library file, by its name, which reaches every declaration, so
    /// the next compile of the library's package translates again only the files whose translation no longer holds.
    library_translations: BTreeMap<Vec<u8>, StoredTranslation>,
}

/// A file's [`KeptTranslation`], encoded, which holds while the file's key does and the answers to what its translation
/// asked, as [`Reach::answers`] hashes them.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredTranslation {
    key: [u8; 16],
    answers: [u8; 32],
    #[serde(with = "whole_bytes")]
    bytes: Vec<u8>,
}

/// A `Vec<u8>` the record holds, written and read in one copy, where serde takes a `Vec` one byte at a time.
mod whole_bytes {
    pub(super) fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_bytes(bytes)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Bytes;

        impl serde::de::Visitor<'_> for Bytes {
            type Value = Vec<u8>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the bytes of a record")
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

        deserializer.deserialize_byte_buf(Bytes)
    }
}

impl StoredTranslation {
    fn of(key: [u8; 16], answers: [u8; 32], translation: &Translation) -> Option<Self> {
        bincode::serde::encode_to_vec(KeptTranslation::from(translation), bincode::config::standard())
            .ok()
            .map(|bytes| Self { key, answers, bytes })
    }

    fn read(&self) -> Option<Translation> {
        bincode::serde::decode_from_slice::<KeptTranslation, _>(&self.bytes, bincode::config::standard())
            .ok()
            .map(|(kept, _)| kept.into())
    }
}

/// The text for the law checker a compile translated of each file, with the hash of the answers its translation read.
#[derive(Default)]
struct Translated {
    files: HashMap<FileId, (Arc<Translation>, [u8; 32])>,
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
    /// The lowering's refusal of a file no error refuses, with each class-like the file declares and the hash of its
    /// source, which holds while the file's source and the project's shared reads are the ones it was made from and the
    /// next analysis leaves the file as it was.
    Lowering(IssueCollection, Vec<Word>, [u8; 16]),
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

/// Each law file's last law check the service holds, which [`IncrementalAnalysisService::law_refusals`] answers from.
///
/// It holds the checks it read or made, the name of the reach one compile's laws phase made each of them over, when one
/// did, and the checks of the store it restored, which it reads only once `law_refusals` runs, so a compile reads none.
#[derive(Default)]
pub struct LawChecks {
    held: HashMap<FileId, CheckedLaw>,
    reach: Option<ObjectId>,
    stored: Option<StoredLaws>,
}

/// The law checks a store holds that the service hasn't read: their blob, the name of the reach one compile's laws
/// phase made each of them over, when one did, and each file analyzed again since the store, whose checks don't hold.
struct StoredLaws {
    objects: Objects,
    blob: ObjectId,
    reach: Option<ObjectId>,
    analyzed: HashSet<FileId>,
}

/// One law file's check as a store keeps it: the law file, its refusals, and the files its laws reached, in file order.
type StoredCheck = (FileId, IssueCollection, Vec<FileId>);

impl LawChecks {
    /// The checks the blob `blob` of `objects` holds, unread, which one compile made over the reach `reach` names, when
    /// one did.
    pub(super) fn stored(objects: &Objects, blob: ObjectId, reach: Option<ObjectId>) -> Self {
        let stored = StoredLaws { objects: Objects::at(objects.folder()), blob, reach, analyzed: HashSet::default() };

        Self { held: HashMap::default(), reach: None, stored: Some(stored) }
    }

    /// How many checks the service read or made.
    pub(super) fn len(&self) -> usize {
        self.held.len()
    }

    /// Forgets each check whose law file, or a file its laws reached, is in `analyzed`, a pass's, but not in
    /// `checked_with`, the files analyzed before the checks were made.
    pub(super) fn forget(&mut self, analyzed: &HashSet<FileId>, checked_with: &HashSet<FileId>) {
        let stale = |file_id: &FileId| analyzed.contains(file_id) && !checked_with.contains(file_id);
        let before = self.held.len();
        self.held.retain(|law_file, checked| !stale(law_file) && !checked.reached.iter().any(stale));
        if self.held.len() != before {
            self.reach = None;
        }
        if let Some(stored) = &mut self.stored {
            stored.analyzed.extend(analyzed.iter().filter(|file_id| !checked_with.contains(*file_id)).copied());
        }
    }

    /// The checks the store holds, when it reads: each but those a file analyzed again since the store made stale.
    fn read_stored(stored: &StoredLaws) -> Option<Vec<StoredCheck>> {
        let bytes = stored.objects.read_blob(stored.blob).ok()?;
        let mut checks: Vec<StoredCheck> = mago_codex::metadata::decode_part(&bytes).ok()?;
        checks.retain(|(law_file, _, reached)| {
            !stored.analyzed.contains(law_file) && !reached.iter().any(|file_id| stored.analyzed.contains(file_id))
        });

        Some(checks)
    }

    /// Reads the store's checks the service holds unread into the checks it holds, but where it holds one already. A
    /// store that doesn't read gives none, so their law files are checked again.
    fn read(&mut self) {
        let Some(stored) = self.stored.take() else {
            return;
        };
        let whole = self.held.is_empty() && stored.analyzed.is_empty();
        let Some(checks) = Self::read_stored(&stored) else {
            return;
        };
        for (law_file, refusals, reached) in checks {
            self.held
                .entry(law_file)
                .or_insert_with(|| CheckedLaw { refusals, reached: reached.into_iter().collect() });
        }
        self.reach = if whole { stored.reach } else { None };
    }

    /// Forgets every check.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// The checks' blob in `objects`, and the name of the reach one compile made each of them over, when one did: the
    /// store's own blob when the service changed none of its checks, else one `batch` writes, unless there's no check.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when the blob can't be written.
    pub(super) fn store(
        &self,
        batch: &Batch,
        objects: &Objects,
    ) -> Result<Option<(Option<ObjectId>, ObjectId)>, OrchestratorError> {
        if let Some(stored) = &self.stored
            && self.held.is_empty()
            && stored.analyzed.is_empty()
            && stored.objects.folder() == objects.folder()
        {
            return Ok(Some((stored.reach, stored.blob)));
        }
        let mut checks: Vec<StoredCheck> = self
            .held
            .iter()
            .map(|(law_file, checked)| {
                let mut reached: Vec<FileId> = checked.reached.iter().copied().collect();
                reached.sort_unstable();

                (*law_file, checked.refusals.clone(), reached)
            })
            .collect();
        let mut reach = self.reach;
        if let Some(stored) = &self.stored {
            let unread = Self::read_stored(stored).unwrap_or_default();
            reach = if self.held.is_empty() && stored.analyzed.is_empty() { stored.reach } else { None };
            checks.extend(unread.into_iter().filter(|(law_file, ..)| !self.held.contains_key(law_file)));
        }
        if checks.is_empty() {
            return Ok(None);
        }
        checks.sort_unstable_by_key(|(law_file, ..)| *law_file);
        let blob = batch.write_blob(&super::encode_part(&checks)?).map_err(super::not_stored)?;

        Ok(Some((reach, blob)))
    }
}

/// The rows the check over flat tables reads of each PHP# file, kept with the analysis by the file's name, so a save
/// reads only the files it changed. Each file's blob is its contents' hash, then its rows as [`Tables::encode`] gives
/// them.
#[derive(Debug, Default)]
pub(super) struct KeptRows {
    /// The store the [`Rows::Stored`] blobs are in.
    objects: Option<Objects>,
    files: Mutex<HashMap<Vec<u8>, Rows>>,
    /// What the runtime tests of each file read, by the file and its contents' hash, while no analysis ran the file
    /// again.
    answers: Mutex<Answers>,
}

type Answers = HashMap<FileId, ([u8; 16], RuntimeTests)>;

#[derive(Debug)]
enum Rows {
    Stored(ObjectId),
    Made(Vec<u8>),
}

impl KeptRows {
    /// The rows the tree `tree` of `objects` holds, unread. A tree that doesn't read holds none.
    pub(super) fn stored(objects: &Objects, tree: ObjectId) -> Self {
        let files = objects.read_tree(tree).map_or_else(
            |_| HashMap::default(),
            |tree| tree.iter().map(|(name, _, blob)| (name.to_vec(), Rows::Stored(blob))).collect(),
        );

        Self { objects: Some(Objects::at(objects.folder())), files: Mutex::new(files), answers: Mutex::default() }
    }

    /// Takes the answers the blob `blob` of `objects` holds. A blob that doesn't read gives none.
    pub(super) fn restore_answers(&mut self, objects: &Objects, blob: ObjectId) {
        let answers = objects.read_blob(blob).ok().and_then(|bytes| mago_codex::metadata::decode_part(&bytes).ok());
        *self.answers.get_mut().unwrap_or_else(PoisonError::into_inner) = answers.unwrap_or_default();
    }

    /// The blob of the answers, written into `batch`. None when there are none.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when the answers don't encode or the blob can't be written.
    pub(super) fn store_answers(&self, batch: &Batch) -> Result<Option<ObjectId>, OrchestratorError> {
        let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        if answers.is_empty() {
            return Ok(None);
        }

        batch.write_blob(&super::encode_part(&*answers)?).map(Some).map_err(super::not_stored)
    }

    /// Forgets the answers of each file `analyzed`, a pass's, holds: what the file reads may have changed.
    pub(super) fn forget_answers(&mut self, analyzed: &HashSet<FileId>) {
        let answers = self.answers.get_mut().unwrap_or_else(PoisonError::into_inner);
        answers.retain(|file, _| !analyzed.contains(file));
    }

    /// The answers kept of `file`, which hold while its contents do.
    fn answers(&self, file: &File) -> Option<RuntimeTests> {
        let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        let (hash, tests) = answers.get(&file.id)?;

        (*hash == file.source_hash()).then(|| tests.clone())
    }

    fn keep_answers(&self, files: &[Arc<File>], tests: &HashMap<FileId, RuntimeTests>) {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.clear();
        answers.extend(
            files.iter().filter_map(|file| Some((file.id, (file.source_hash(), tests.get(&file.id)?.clone())))),
        );
    }

    /// The rows of `file`, kept from the last time its contents were read, else read now and kept. Every file's
    /// answers are forgotten when what it declares changed, since a test in any file may read it.
    fn of(&self, file: &File) -> Option<Encoded> {
        let kept = self.blob(&file.name);
        let kept = kept.as_deref().and_then(Self::parts);
        if let Some((hash, whole, declared)) = kept
            && hash == file.source_hash()
        {
            return Some(Encoded { whole: whole.to_vec(), declared: declared.to_vec() });
        }
        let rows = Tables::encode(&LocalArena::new(), file).ok()?;
        if kept.is_none_or(|(_, _, declared)| declared != rows.declared) {
            self.answers.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
        let parts = (file.source_hash(), rows.whole.as_slice(), rows.declared.as_slice());
        let blob = bincode::encode_to_vec(parts, bincode::config::standard()).ok()?;
        self.files.lock().unwrap_or_else(PoisonError::into_inner).insert(file.name.to_vec(), Rows::Made(blob));

        Some(rows)
    }

    /// The contents' hash, whole rows and declared rows a file's blob holds.
    fn parts(blob: &[u8]) -> Option<([u8; 16], &[u8], &[u8])> {
        Some(bincode::borrow_decode_from_slice(blob, bincode::config::standard()).ok()?.0)
    }

    fn blob(&self, name: &[u8]) -> Option<Vec<u8>> {
        self.blob_of(self.files.lock().unwrap_or_else(PoisonError::into_inner).get(name)?)
    }

    /// Forgets the rows of each file `holds` doesn't name, and every file's answers when there is one.
    fn retain(&self, holds: impl Fn(&[u8]) -> bool) {
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        let before = files.len();
        files.retain(|name, _| holds(name));
        if files.len() != before {
            self.answers.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
    }

    /// The tree of the rows of each file, in `objects`, writing into `batch` each blob the store doesn't
    /// hold. None when there are no rows.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when a blob or the tree can't be written.
    pub(super) fn store(&self, batch: &Batch, objects: &Objects) -> Result<Option<ObjectId>, OrchestratorError> {
        let held = self.objects.as_ref().filter(|held| held.folder() == objects.folder());
        let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        let mut tree = Tree::new();
        for (name, rows) in files.iter() {
            let id = match rows {
                Rows::Made(blob) => batch.write_blob(blob).map_err(super::not_stored)?,
                Rows::Stored(id) if held.is_some() => *id,
                Rows::Stored(_) => {
                    let Some(blob) = self.blob_of(rows) else {
                        continue;
                    };
                    batch.write_blob(&blob).map_err(super::not_stored)?
                }
            };
            tree.insert(name.clone(), Kind::Blob, id);
        }
        if tree.iter().next().is_none() {
            return Ok(None);
        }

        batch.write_tree(&tree).map(Some).map_err(super::not_stored)
    }

    fn blob_of(&self, rows: &Rows) -> Option<Vec<u8>> {
        match rows {
            Rows::Made(blob) => Some(blob.clone()),
            Rows::Stored(id) => self.objects.as_ref()?.read_blob(*id).ok(),
        }
    }
}

/// What the next compile into a folder keeps of one file.
enum Record {
    Accepted(StoredFile),
    Refused(RefusedFile),
}

/// What [`CompiledFiles`] keeps of one file: its compiled file's key, the names of the reads its lowering made, which
/// the next compile fingerprints again to check the key, its inline forms, what its inputs depend on, as
/// [`LoweredUnit`] holds them, and what its compiled file names beside its code, as [`named_hash`] hashes it. The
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
    /// Each `new` and attribute of a named class the file writes, whose parameters are what its key takes of the
    /// constructor.
    constructions: Vec<Construction>,
    forms: Vec<(Vec<u8>, InlineForm)>,
    namespace_classes: Vec<Word>,
    reaches_extension: bool,
    /// Each class the file runs as, as its lowering declared it, by its full PHP name.
    classes: Vec<Word>,
    /// Each global function the file's `[Export]` methods give, with the method it calls, as its lowering gave them.
    exports: Vec<(Word, Word)>,
    named: [u8; 16],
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
        let bytes = whole_bytes::deserialize(deserializer)?;
        let (file, _) =
            bincode::serde::decode_from_slice(&bytes, bincode::config::standard()).map_err(serde::de::Error::custom)?;

        Ok(Self { file, bytes: Some(bytes) })
    }
}

/// What the files' analysis read from other files, as [`IncrementalAnalysisService::reads`] gives it: the files whose
/// bodies each file read, once for every PHP# file what the extensions read, and the own reads of each file a step
/// asked for, which [`IncrementalAnalysisService::read_own`] builds.
struct ProjectReads {
    /// The file and the signature hash of each declaration of a file the library's codex doesn't hold, by its symbol.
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

/// The file of a reference's `origin`: the file a symbol's class is declared in, as `declaration` finds it in
/// `declarations`, or the file itself.
fn origin_file(
    service: &IncrementalAnalysisService,
    declarations: &HashMap<SymbolIdentifier, (FileId, u64)>,
    origin: ReferenceOrigin,
) -> Option<FileId> {
    match origin {
        ReferenceOrigin::Symbol(symbol) => {
            service.declaration(declarations, &(symbol.0, empty_word())).map(|(file_id, _)| file_id)
        }
        ReferenceOrigin::File(name) => Some(FileId::new(name.as_bytes())),
    }
}

/// The read of the library form `name`, fingerprinted as `forms` holds it now.
fn form_read(forms: &Fingerprints<'_>, name: Word) -> Read {
    Read { name, fingerprint: forms.get(name.as_bytes()) }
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

    /// Every input the compiled files of this record name in their headers, each once, from [`Self::paths`]: each path
    /// with the stamp it holds there, and the hash of the declarations a file reads through it, or all zero where a file
    /// counts it by its stamp, as the header names it. The inputs every file reads, which [`Self::every_file_inputs`]
    /// gives, are among them only where a file names one itself.
    #[must_use]
    pub fn inputs(&self) -> Vec<Input> {
        // Whether a file names each path by its stamp, then through its declarations.
        let mut named = vec![[false; 2]; self.paths.len()];
        for (place, by_declarations) in self.files.values().flat_map(|file| &file.inputs) {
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
            RefusedFile::Lowering(_, classes, _) => (name, classes.as_slice()),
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
        self.refused.retain(|_, refused| matches!(refused, RefusedFile::Errors(..) | RefusedFile::Lowering(..)));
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

/// The hash of what a compiled file names beside its code: the `declarations_hash` of its source and each of its
/// `inputs` in their order. The stamp of an input is no part of it, since the generation stamps each input once. A
/// compile keeps a compiled file unread while this hash holds.
#[allow(clippy::little_endian_bytes)]
fn named_hash(declarations_hash: [u8; 16], inputs: &[NamedInput]) -> [u8; 16] {
    let mut bytes = declarations_hash.to_vec();
    for NamedInput { path, by_declarations } in inputs {
        bytes.extend((path.len() as u64).to_le_bytes());
        bytes.extend(path);
        bytes.push(u8::from(*by_declarations));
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

/// A class whose methods marked `[McpTool]` an MCP server serves, spec section 29, which `routes.mcp` lists and calls
/// by each tool's name.
#[derive(Debug, PartialEq, Eq)]
pub struct McpServer {
    /// The file that declares it.
    pub file_id: FileId,
    /// The fully qualified name of the class.
    pub class: Word,
    /// Each tool, the inherited ones first, then in the order their class declares their methods.
    pub tools: Vec<McpToolRow>,
}

/// One MCP tool of an [`McpServer`].
#[derive(Debug, PartialEq, Eq)]
pub struct McpToolRow {
    /// The tool's name: what its `[McpTool]` names it, and else its method's.
    pub name: Word,
    pub method: Word,
    /// What its `[McpTool]` says it does.
    pub description: Vec<u8>,
    /// The fully qualified name of the struct it takes.
    pub argument: Word,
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
    /// Returns `true` for a file whose edit can make a `.sharpc` file stale.
    fn is_source(&self, file: &File) -> bool {
        is_project_source(file)
            && !(self.package_sources_only && Path::new(String::from_utf8_lossy(&file.name).as_ref()).is_absolute())
    }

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
                self.count(|work| work.reach_walks += 1);
                let mut reach = Reach::new(&self.codebase, &self.native_symbol_references);
                reach.retain_law_files(|file_id| {
                    self.database.get_ref(&file_id).is_ok_and(|file| file.file_type == FileType::Host)
                });

                reach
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
                self.count(|work| work.cascade_walks += 1);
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

    /// Every PHP# class with a method marked `[McpTool]`, its own or one it inherits, spec section 29, by its full
    /// name.
    #[must_use]
    pub fn mcp_servers(&self) -> Vec<McpServer> {
        let mut servers: Vec<McpServer> = self
            .codebase
            .class_like_rows()
            .values()
            .filter(|class| class.flags.is_sharp())
            .filter_map(|class| {
                let metadata = self.codebase.get_class_like(class.name)?;
                let mut tools: Vec<((usize, u32), McpToolRow)> = metadata
                    .declaring_method_ids
                    .values()
                    .filter_map(|id| {
                        let method = self.codebase.get_method(id.get_class_name(), id.get_method_name())?;
                        let name = self.codebase.mcp_tool_name(method)?;
                        let attribute =
                            method.attributes.iter().find(|found| found.name.as_bytes() == b"Sharp\\Net\\McpTool")?;
                        // A base class's tools come before those of the class that extends it.
                        let depth = self.codebase.get_class_like(id.get_class_name())?.all_parent_classes.len();
                        let description =
                            self.codebase.attribute_text(attribute, 0, b"description").unwrap_or_default();
                        let argument = method
                            .parameters
                            .first()?
                            .type_metadata
                            .as_ref()?
                            .type_union
                            .get_single_named_object()?
                            .name;
                        let argument =
                            self.codebase.get_class_like(argument).map_or(argument, |argument| argument.original_name);

                        Some((
                            (depth, method.span.start.offset),
                            McpToolRow {
                                name: word(name),
                                method: method.original_name,
                                description: description.to_vec(),
                                argument,
                            },
                        ))
                    })
                    .collect();
                if tools.is_empty() {
                    return None;
                }
                tools.sort_by_key(|(place, _)| *place);

                Some(McpServer {
                    file_id: class.file_id,
                    class: class.original_name,
                    tools: tools.into_iter().map(|(_, tool)| tool).collect(),
                })
            })
            .collect();
        servers.sort_by(|a, b| a.class.as_bytes().cmp(b.class.as_bytes()));

        servers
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
    /// compilation, and the [`CompiledFiles`] the next compile keeps files by, of `folder`.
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
    /// The folder's `write` takes the bytes of each compiled file the folder accepts as soon as they are made, once the
    /// laws are checked, so a compile that fails after that may have written some of them.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, when re-analyzing a file fails, or when `compiled`,
    /// `stamp` or `check` fails.
    #[allow(clippy::too_many_arguments)]
    pub fn compile<Written>(
        &mut self,
        folder: Folder<'_, Written>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
        standard_library: &Library,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<Compiled<Written>, OrchestratorError>
    where
        Written: Send,
    {
        self.runtime_tests = OnceLock::new();
        self.compile_checking(folder, stamp, Some(check), standard_library, refusing)
    }

    /// Lowers the files [`Self::set_lowering_files`] names into `folder` alone, as [`Self::compile`] lowers them into
    /// the folder the extension hosts load from, checking no law and recording none. The next [`Self::compile`] takes
    /// each of these lowerings in place of lowering its file again, where it would lower the file the same.
    ///
    /// # Errors
    ///
    /// Returns the errors [`Self::compile`] returns.
    pub fn compile_ahead<Written>(
        &mut self,
        folder: Folder<'_, Written>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        standard_library: &Library,
    ) -> Result<Compiled<Written>, OrchestratorError>
    where
        Written: Send,
    {
        self.lowered_ahead = None;
        let unchecked = None::<NoLawCheck>;
        let none_refused = |_| IssueCollection::default();
        self.compile_checking(folder, stamp, unchecked, standard_library, none_refused)
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_checking<Written>(
        &mut self,
        folder: Folder<'_, Written>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        check: Option<
            impl FnOnce(
                Vec<Arc<Translation>>,
                &Reach,
                &HashSet<FileId>,
            ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
        >,
        standard_library: &Library,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<Compiled<Written>, OrchestratorError>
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
        let mut first = Target::new(folder, errors);
        let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let (library, rest): (Vec<_>, Vec<_>) = files.iter().partition(|file| file.is_standard_library);
        let ahead = if check.is_some() { self.lowered_ahead.take() } else { None };
        let (mut lowerings, ahead) = match ahead {
            Some(Ahead { lowerings, errors, lowered, forms }) => (lowerings, Some((errors, lowered, forms))),
            None => (Vec::new(), None),
        };
        let declarations = self.declarations_name();
        let reach = self.reach(declarations);
        let effects = self.effects_over(declarations);
        let reads = self.reads(effects);
        // A library file inlines the forms whose body is one call of an engine function, which call no other form, so
        // no library file's lowering is needed to take them. Whether it keeps its compiled file reads their
        // fingerprints, and the files that keep theirs give the forms the others' lowering and keys read.
        // A file the analysis didn't reach, under the same shared inputs, gives the forms the last record holds of it.
        let shared = reads.shared() == first.folder.last.key_inputs.shared;
        let recorded = |file: &File| {
            let unchanged = shared && !self.analyzed_files.contains(&file.id);
            first.folder.last.files.get(file.name.as_ref()).filter(|_| unchanged)
        };
        let reached: Vec<&Arc<File>> = library.iter().copied().filter(|file| recorded(file).is_none()).collect();
        let mut engine_calls = self.engine_call_forms(&reached, &first.errors, effects, session.as_ref())?;
        engine_calls.extend(
            library
                .iter()
                .filter_map(|file| recorded(file))
                .flat_map(|stored| &stored.file.forms)
                .filter(|(_, form)| form.is_engine_call())
                .cloned(),
        );
        let engine_fingerprints = Fingerprints::of(&engine_calls, None);
        let engine_forms: InlineForms = engine_calls.into_iter().collect();
        self.keep(&mut first, &library, &reads, &engine_fingerprints, effects)?;
        self.lower_into(&mut first, &library, &[], &engine_forms, &reach, effects, session.as_ref(), &mut lowerings)?;
        let forms = first.library_forms(&library, &lowerings);
        let codex = self.library.as_deref();
        let fingerprints = Fingerprints::of(&forms, codex);
        let forms = self.inline_forms(forms);
        self.keep(&mut first, &rest, &reads, &fingerprints, effects)?;
        let taken: Vec<Taken<'_>> = ahead
            .iter()
            .filter(|(.., forms)| *forms == fingerprints.own)
            .map(|(errors, lowered, _)| (errors, lowered))
            .collect();
        self.lower_into(&mut first, &rest, &taken, &forms, &reach, effects, session.as_ref(), &mut lowerings)?;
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
                &[],
                &forms,
                &reach,
                effects,
                session.as_ref(),
                &mut lowerings,
            )?;
        };
        lowering.end();

        let forms_ahead = check.is_none().then(|| fingerprints.own.clone());
        let mut translated = Translated::default();
        let refused = match check {
            Some(check) => self.check_laws(
                check,
                &first,
                &files,
                &library,
                &rest,
                &forms,
                &reach,
                session.as_ref(),
                declarations,
                &errored,
                &lowered_again,
                &rechecked,
                &mut lowerings,
                &mut translated,
            )?,
            None => HashMap::default(),
        };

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
        let mut holds_markup = false;
        for file in &files {
            holds_markup |= is_markup_name(&file.name);
            folder_files.entry(folder_of(&file.name)).or_default().push(&file.name);
        }
        let mut names = InputNames::default();
        let composer_lock = names.id(Cow::Borrowed(COMPOSER_LOCK));
        // Each input of every file, and each path a file a folder keeps unread names in its record, is stamped before any
        // file's inputs are built, so a file none of whose inputs changed is kept with none built.
        let markup_present = holds_markup.then(|| names.id(Cow::Borrowed(MARKUP_PRESENT)));
        let mut stamped_first: BTreeMap<PathId, &[u8]> = BTreeMap::from([(composer_lock, COMPOSER_LOCK)]);
        if let Some(id) = markup_present {
            stamped_first.insert(id, MARKUP_PRESENT);
        }
        let mut every_file_paths: Vec<InputPath> = read_by_every_file
            .iter()
            .filter_map(|file_id| self.database.get_ref(file_id).ok())
            .filter(|file| self.is_source(file))
            .map(|file| {
                let id = names.id(Cow::Borrowed(file.name.as_ref()));
                stamped_first.insert(id, file.name.as_ref());
                (id, [0; 16])
            })
            .chain(std::iter::once((composer_lock, [0; 16])))
            .chain(markup_present.map(|id| (id, [0; 16])))
            .collect();
        let first_recorded = first.recorded(&mut names, &mut stamped_first);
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
            holds_markup,
        );
        let (names, places) = names.ordered();
        stamps = stamps.into_iter().map(|(id, input)| (places[id as usize], input)).collect();
        let in_byte_order = |recorded: &[Option<PathId>]| -> Vec<Option<PathId>> {
            recorded.iter().map(|id| id.map(|id| places[id as usize])).collect()
        };
        let first_recorded = in_byte_order(&first_recorded);
        let in_place = |paths: &mut Vec<InputPath>| {
            for path in paths.iter_mut() {
                path.0 = places[path.0 as usize];
            }
            in_path_order(paths);
        };
        in_place(&mut every_file_paths);
        first_inputs.input_paths.values_mut().for_each(in_place);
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
            files
                .iter()
                .filter(|file| first_inputs.accepted(&first, file, &lowerings))
                .flat_map(|file| first_inputs.input_paths.get(&file.id).into_iter().flatten().copied())
                .map(|(id, _)| id)
                .filter(|id| !stamps.contains_key(id) && !std::mem::replace(&mut seen[*id as usize], true))
                .map(|id| (id, names[id as usize].as_ref()))
                .collect()
        };
        stamps.extend(stamp_each(&stamp, read_paths)?);
        inputs.end();
        let write = Phase::start("write");
        let made_ahead = forms_ahead.map(|forms| (first.errors.clone(), first.lowered.clone(), forms));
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
            &translated,
        )?;
        write.end();
        if let Some((errors, lowered, forms)) = made_ahead {
            self.lowered_ahead = Some(Ahead { lowerings, errors, lowered, forms });
        }

        Ok(compiled)
    }

    /// Checks again, through `check`, the laws of each law file a file of `lowered_again` reaches, keeps each law
    /// file's check, and gives the issues of each file whose law is not proved.
    #[allow(clippy::too_many_arguments)]
    fn check_laws<Written>(
        &mut self,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
        first: &Target<'_, Written>,
        files: &[Arc<File>],
        library: &[&Arc<File>],
        rest: &[&Arc<File>],
        forms: &InlineForms,
        reach: &Reach,
        session: Option<&ExternalAnalysisSession>,
        declarations: ObjectId,
        errored: &HashSet<FileId>,
        lowered_again: &HashSet<FileId>,
        rechecked: &HashSet<FileId>,
        lowerings: &mut [Lowering],
        made: &mut Translated,
    ) -> Result<HashMap<FileId, IssueCollection>, OrchestratorError> {
        let laws = Phase::start("laws");
        let mut stored = Vec::new();
        let translated_only: Vec<&Arc<File>> = files
            .iter()
            .filter(|file| {
                let Some((_, record)) = first.kept.get(&file.id).filter(|_| rechecked.contains(&file.id)) else {
                    return false;
                };
                let held = first
                    .folder
                    .last
                    .translations
                    .get(file.name.as_ref())
                    .filter(|held| held.key == record.key)
                    .and_then(|held| {
                        let translation = held.read()?;
                        (reach.answers(translation.asked(), &self.codebase) == held.answers).then_some(translation)
                    });
                let translate = held.is_none();
                stored.extend(held);

                translate
            })
            .collect();
        let refusals = &first.errors;
        let effects = self.effects_over(declarations);
        let translation = Phase::start("translation");
        let translated = self.checked_all(&translated_only, forms, refusals, effects, session, |checked, _, _| {
            translate(checked, reach, &self.codebase)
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
        let (_, reached_by_laws) = self.law_reach(reach);
        for (file_id, state) in &mut self.file_states {
            if !reached_by_laws.contains(file_id) && state.lowering_input.is_some() {
                state.release_lowering_input();
            }
        }
        // A file the last analysis kept no lowering input for is analyzed again against the codebase that analysis saw,
        // so it sends the provider requests that analysis sent, and every read their answers rest on is one the
        // analysis already holds.
        debug_assert!(
            session.is_none_or(|session| {
                let lowering = session.take_reads();
                let held = super::code_reads(&self.file_states, &self.pass_reads);
                let held_issues = super::extension_reads(&self.file_states, &self.pass_reads);
                lowering
                    .files
                    .values()
                    .chain([&lowering.project_hooks])
                    .all(|reads| held.includes(&reads.code) && held_issues.includes(&reads.issues))
            }),
            "lowering read the codebase where the analysis it follows did not"
        );
        let mut translations: Vec<Arc<Translation>> = Vec::new();
        for file in library.iter().chain(rest) {
            if let Some(translation) = first.lowered.get(&file.id).and_then(|lowering| lowerings[*lowering].1.take()) {
                let translation = Arc::new(translation);
                let answers = reach.answers(translation.asked(), &self.codebase);
                made.files.insert(file.id, (Arc::clone(&translation), answers));
                translations.push(translation);
            }
        }
        for (file, translation) in translated_only.iter().zip(translated) {
            if let Ok(translation) = translation {
                let translation = Arc::new(translation);
                let answers = reach.answers(translation.asked(), &self.codebase);
                made.files.insert(file.id, (Arc::clone(&translation), answers));
                translations.push(translation);
            }
        }
        translations.extend(stored.into_iter().map(Arc::new));
        // The codex's translations are the library's declarations a law takes, so only a law checked again reads them.
        if !rechecked.is_empty() {
            translations.extend(self.codex_translations()?);
        }
        let refused = check(translations, reach, errored)
            .map_err(|error| OrchestratorError::General(format!("The laws could not be checked: {error}.")))?;
        // Each law file's check: this one's for a law file whose laws were checked again, and its kept refusal for the
        // rest, which [`Self::law_refusals`] answers from until a file it reaches is analyzed again. When no law is
        // checked again over the reach the stored checks were made over, those are this compile's checks.
        let (law_files, _) = self.law_reach(reach);
        let checked_again =
            |law_file: FileId| reach.files(law_file).iter().any(|file_id| lowered_again.contains(file_id));
        match &mut self.checked_laws.stored {
            Some(stored)
                if stored.reach == Some(declarations) && !law_files.iter().any(|law_file| checked_again(*law_file)) =>
            {
                stored.analyzed.clear();
                self.checked_laws.held.clear();
            }
            _ => {
                let held = law_files
                    .into_iter()
                    .map(|law_file| {
                        let refusals = match first.kept_refusals.get(&law_file) {
                            _ if checked_again(law_file) => refused.get(&law_file).cloned().unwrap_or_default(),
                            Some(RefusedFile::Laws(_, issues)) => issues.clone(),
                            _ => IssueCollection::default(),
                        };
                        (law_file, CheckedLaw::new(refusals, reach, law_file))
                    })
                    .collect();
                self.checked_laws = LawChecks { held, reach: Some(declarations), stored: None };
            }
        }
        laws.end();

        Ok(refused)
    }

    /// Keeps in `target` each of `files` whose key holds in its folder, as [`Self::kept`] finds it with `reads`, `forms`
    /// and `effects`. The folder's record holds no file another checker build compiled, as [`CompiledFiles::decode`]
    /// reads it.
    fn keep<Written>(
        &self,
        target: &mut Target<'_, Written>,
        files: &[&Arc<File>],
        reads: &ProjectReads,
        forms: &Fingerprints<'_>,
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
        forms: &Fingerprints<'_>,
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
            RefusedFile::Lowering(_, _, source) => {
                !file.is_standard_library
                    && !errors.contains_key(&file.id)
                    && *source == file.source_hash()
                    && !self.analyzed_files.contains(&file.id)
                    && reads.shared() == last.key_inputs.shared
            }
        };

        if !holds {
            return None;
        }

        last.refused.remove(file.name.as_ref())
    }

    /// Lowers for `target` each of `files` its folder keeps no compiled file or refusal of, with `forms` to inline, as
    /// [`Self::lower_all`] lowers it, into `lowerings`. A file one of `taken` lowered, which neither it nor `target`
    /// refuses, takes that lowering instead, since a file's lowering rests only on its errors and the forms it inlines,
    /// and `taken` holds only those that inline `target`'s.
    #[allow(clippy::too_many_arguments)]
    fn lower_into<Written>(
        &self,
        target: &mut Target<'_, Written>,
        files: &[&Arc<File>],
        taken: &[Taken<'_>],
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
            let found = taken.iter().find_map(|(errors, lowered)| {
                let refused = errors.contains_key(&file.id) || target.errors.contains_key(&file.id);

                lowered.get(&file.id).filter(|_| !refused)
            });
            match found {
                Some(lowering) => {
                    target.lowered.insert(file.id, *lowering);
                }
                None => stale.push(*file),
            }
        }
        self.count(|work| work.lowered.extend(stale.iter().map(|file| file.id)));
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
        holds_markup: bool,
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
        // A file the scope leaves unlowered is read through its declarations too unless an error refuses it, as the
        // compile of the whole workspace reads it, so a scoped compile writes the bytes the whole one writes.
        let unlowered: Vec<Arc<File>> = self.lowering_files.as_ref().map_or_else(Vec::new, |scope| {
            self.database
                .files()
                .filter(|file| {
                    file.file_type == FileType::Host && Dialect::of(file).is_sharp() && !scope.contains(&file.id)
                })
                .collect()
        });
        let read_by_declarations: HashMap<FileId, [u8; 16]> = files
            .iter()
            .filter(|file| inputs.accepted(target, file, lowerings))
            .chain(
                unlowered
                    .iter()
                    .filter(|file| !inputs.refused.contains_key(&file.id) && !target.errors.contains_key(&file.id)),
            )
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
            self.count(|work| work.inputs_built.push(file.id));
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
            let namespace_class_files = namespace_classes.iter().filter(|_| self.is_source(file)).flat_map(|class| {
                let class = short_name(class);

                let extensions: &[&str] =
                    if holds_markup { &[".sharp", ".sharphtml", ".php"] } else { &[".sharp", ".php"] };

                extensions
                    .iter()
                    .map(move |extension| Cow::Owned([folder, class.as_bytes(), extension.as_bytes()].concat()))
            });
            // Spec section 26 applies the extensions of the file's namespace with no import, so a file whose code reaches
            // an extension compiles to other code when a file of its folder gains, changes or loses one. Its inputs are
            // the folder's listing and each `.sharp` file in it. A call no extension reaches can't change this way: a
            // member the type declares wins, and a call with no member is a compile error.
            let namespace_files: Vec<Cow<'names, [u8]>> = if reaches_extension && self.is_source(file) {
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
                .filter(|source| source.id == file.id || self.is_source(source))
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
        translated: &Translated,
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
        let named = |own: &[InputPath]| -> Vec<NamedInput> {
            own.iter()
                .map(|&(id, declarations_hash)| NamedInput {
                    path: stamps[&id].path.clone(),
                    by_declarations: declarations_hash != [0; 16],
                })
                .collect()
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
                        RefusedFile::Lowering(issues, classes, source) => {
                            refused_with(file, issues.clone(), RefusedFile::Lowering(issues, classes, source))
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
                    let inputs = named(&paths);
                    let held = named_hash(declarations_hash, &inputs);
                    let (unchanged, key) = (held == record.named, record.key);
                    let next = CompiledFile { named: held, inputs: own_inputs(&paths), ..record };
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
                    let Some(bytes) = with_inputs(&bytes, declarations_hash, &inputs) else {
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
                            return Ok(refused_with(
                                file,
                                issues.clone(),
                                RefusedFile::Lowering(issues.clone(), self.declared_classes(file), file.source_hash()),
                            ));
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
                let classes: Vec<Word> = unit.classes().iter().map(mago_word::word).collect();
                self.narrow_constructions(&mut reads.signatures, unit.constructions(), &classes);
                reads.inlined = unit.inlined().to_vec();
                reads.function_types = unit.function_types().to_vec();
                let key = key(file.source_hash(), &reads);
                let next = CompiledFile {
                    key,
                    inlined: reads.inlined,
                    function_types: reads.function_types,
                    constructions: unit.constructions().to_vec(),
                    forms: forms.clone(),
                    namespace_classes: namespace_classes.clone(),
                    reaches_extension: *reaches_extension,
                    classes,
                    exports: unit
                        .exports()
                        .iter()
                        .map(|(function, method)| (mago_word::word(function), mago_word::word(method)))
                        .collect(),
                    named: [0; 16],
                    inputs: Vec::new(),
                };
                if let Some(issues) = issues {
                    return Ok(refused_with(file, issues.clone(), RefusedFile::Laws(Box::new(next), issues)));
                }
                let paths = paths.unwrap_or_default();
                let inputs = named(&paths);
                let held = named_hash(declarations_hash, &inputs);
                let bytes = encode(unit, file.contents(), key, declarations_hash, &inputs);

                Ok((
                    file,
                    Compilation::Accepted(write(file, bytes)),
                    Some(Record::Accepted(StoredFile::made(CompiledFile {
                        named: held,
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
                    let held = |translations: &BTreeMap<Vec<u8>, StoredTranslation>| {
                        translations.get(file.name.as_ref()).filter(|held| held.key == record.key).cloned()
                    };
                    let translation = match translated.files.get(&file.id) {
                        Some((translation, answers)) => StoredTranslation::of(record.key, *answers, translation),
                        None => held(&last.translations),
                    };
                    next.translations.extend(translation.map(|translation| (file.name.to_vec(), translation)));
                    // The codex build checks what these rest on, so each is carried whatever its key.
                    let library = last.library_translations.get(file.name.as_ref()).cloned();
                    next.library_translations.extend(library.map(|translation| (file.name.to_vec(), translation)));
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
        self.count(|work| work.kept_files += next.files.values().filter(|stored| stored.bytes.is_some()).count());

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
        forms: &Fingerprints<'_>,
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
        forms: &Fingerprints<'_>,
        effects: &Effects,
    ) -> [u8; 16] {
        self.count(|work| work.current_keys.push(file.id));
        let mut current = reads.of(file);
        self.narrow_constructions(&mut current.signatures, &record.constructions, &record.classes);
        current.inlined = record.inlined.iter().map(|read| form_read(forms, read.name)).collect();
        current.function_types =
            record.function_types.iter().map(|read| self.function_type_read(effects, read.name)).collect();

        key(file.source_hash(), &current)
    }

    /// Narrows each read of the constructor of a class in `constructions`, of a file declaring `classes`, to what the
    /// file's compiled code takes of it: the signature without its parameters, and those the file's calls fill. So a
    /// parameter with a default that no call passes leaves the file's key as it was. The read stays the whole
    /// signature where the file takes more of the constructor than its calls fill: where it declares a class below,
    /// which calls it as its parent, where a call spreads a list, or leaves out a parameter that takes the caller's
    /// position, and where the class is generic, whose type arguments the call's parameters give.
    #[allow(clippy::little_endian_bytes)]
    fn narrow_constructions(&self, signatures: &mut [Read], constructions: &[Construction], classes: &[Word]) {
        for calls in constructions.chunk_by(|first, second| first.class == second.class) {
            let class = calls[0].class;
            let name = word([class.as_bytes(), b"::__construct"].concat());
            let Some(read) = signatures.iter_mut().find(|read| read.name == name) else {
                continue;
            };
            let Some(metadata) = self.codebase.get_class_like(class) else {
                continue;
            };
            if !metadata.flags.is_sharp()
                || !metadata.kind.is_class()
                || !metadata.template_types.is_empty()
                || classes.iter().any(|declared| *declared != class && self.codebase.is_instance_of(*declared, class))
            {
                continue;
            }
            let Some(constructor) = self.codebase.get_method(class, word("__construct")) else {
                continue;
            };
            let filled = calls.iter().try_fold(0, |filled, call| {
                let positional = call.positional as usize;
                if call.spread
                    || constructor
                        .parameters
                        .iter()
                        .skip(positional)
                        .any(|parameter| parameter.flags.is_caller_position())
                {
                    return None;
                }

                call.named.iter().try_fold(filled.max(positional), |filled, named| {
                    let place = constructor.parameters.iter().position(|parameter| {
                        parameter.name.0.as_bytes().strip_prefix(b"$") == Some(named.as_bytes())
                    })?;

                    Some(filled.max(place + 1))
                })
            });
            let Some(hashes) = self.call_hashes(class) else {
                continue;
            };
            let Some(taken) = filled.and_then(|filled| hashes.get(..=filled)) else {
                continue;
            };
            let bytes: Vec<u8> = taken.iter().flat_map(|hash| hash.to_le_bytes()).collect();
            read.fingerprint = xxh3_64(&bytes);
        }
    }

    /// What a call of the constructor `class` declares can take of it, as its file's signature holds it.
    fn call_hashes(&self, class: Word) -> Option<&[u64]> {
        let file = self.codebase.get_class_like(class)?.span.file_id;
        let node = self.codebase.file_signatures.get(&file)?.ast_nodes.iter().find(|node| node.name == class)?;
        let constructor = node.children.iter().find(|child| child.is_function && child.name == word("__construct"))?;

        Some(&constructor.call_hashes)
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
        // The library's declarations are not built: [`Self::declaration`] finds one where the library's codex holds it.
        let held = self.library.as_ref().map(|library| &library.metadata.file_signatures);
        let mut signatures: Vec<_> = self
            .codebase
            .file_signatures
            .iter()
            .filter(|(file_id, _)| held.is_none_or(|library| !library.contains_key(*file_id)))
            .collect();
        signatures.sort_unstable_by_key(|(file_id, _)| **file_id);
        let declared: usize = signatures
            .iter()
            .map(|(_, signature)| signature.ast_nodes.iter().map(|node| 1 + node.children.len()).sum::<usize>())
            .sum();
        let mut declarations: HashMap<SymbolIdentifier, (FileId, u64)> = HashMap::with_capacity(declared);
        for (file_id, signature) in signatures {
            for node in &signature.ast_nodes {
                // Which file the codebase keeps matters only for a name an earlier file declared too.
                let mut replaces: Option<bool> = None;
                let mut declare = |symbol: SymbolIdentifier, hash: u64| match declarations.entry(symbol) {
                    Entry::Vacant(slot) => {
                        slot.insert((*file_id, hash));
                    }
                    Entry::Occupied(mut slot) => {
                        if *replaces
                            .get_or_insert_with(|| self.kept_file(node.name, node.is_function) == Some(*file_id))
                        {
                            slot.insert((*file_id, hash));
                        }
                    }
                };
                declare((node.name, empty_word()), node.signature_hash);
                for child in &node.children {
                    declare((node.name, self.member_key(node.name, child)), child.signature_hash);
                }
            }
        }

        let mut bodies: HashMap<FileId, HashSet<FileId>> = HashMap::default();
        // The methods whose return comes from their body are the ones the service declared returns for.
        let from_body = self.declared_returns.keys().filter(|key| {
            self.codebase
                .function_likes
                .get(key)
                .is_some_and(|method| method.return_from_body.is_some() && method.return_type_metadata.is_some())
        });
        let from_body: HashSet<_> = from_body.copied().collect();
        let read = self
            .native_symbol_references
            .member_reads_of(&from_body)
            .map(|(reader, method)| (method, ReferenceOrigin::Symbol(reader)));
        let referenced = from_body
            .iter()
            .flat_map(|method| self.native_symbol_references.referrers_of(method).map(move |origin| (*method, origin)));
        for (method, origin) in referenced.chain(read) {
            let Some((_, method_file, _)) = self.declared(&declarations, method) else {
                continue;
            };
            if let Some(origin) = origin_file(self, &declarations, origin)
                && origin != method_file
            {
                bodies.entry(origin).or_default().insert(method_file);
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
            .flat_map(|read| {
                // A member's signature is its own, apart from its class's.
                let members = [empty_word(), read.symbol.1];
                let count = if read.symbol.1.is_empty() { 1 } else { 2 };

                self.with_ancestors(read.symbol.0)
                    .into_iter()
                    .flat_map(move |class| members.into_iter().take(count).map(move |member| (class, member)))
            })
            .filter_map(|symbol| self.declared(&declarations, symbol))
            .map(|(target, target_file, hash)| (Read { name: target.0, fingerprint: hash }, target_file))
            .collect();
        let mut shared_listed: Vec<Read> = extension_reads.listings.iter().map(answered).collect();
        shared_signatures.sort();
        shared_signatures.dedup();
        shared_listed.sort();
        shared_listed.dedup();

        ProjectReads { declarations, bodies, own: Mutex::default(), shared_signatures, shared_listed }
    }

    /// The file the codebase keeps for a declaration several files hold, as two polyfill files each declare one
    /// function, else the one in the first file by id, so every compile fingerprints the same one.
    fn kept_file(&self, name: Word, is_function: bool) -> Option<FileId> {
        if is_function {
            self.codebase.get_function(name).map(|function| function.span.file_id)
        } else {
            self.codebase
                .get_class_like(name)
                .map(|class| class.span.file_id)
                .or_else(|| self.codebase.get_constant(name).map(|constant| constant.span.file_id))
        }
    }

    /// The key of `member` in the declarations of `class`.
    fn member_key(&self, class: Word, member: &mago_codex::signature::DefSignatureNode) -> Word {
        if !member.is_function || self.codebase.class_like_row(class).is_some_and(|row| row.exact_names) {
            member.name
        } else {
            member.name.to_ascii_lowercase()
        }
    }

    /// The file and the signature hash of the declaration `symbol` names: the one in `project`, which holds the
    /// declarations of the files the library's codex doesn't, or the one in the codex, found there as it is read, so a
    /// compile builds none of the library's. A name both hold is the one the codebase keeps, else the one in the first
    /// file by id.
    fn declaration(
        &self,
        project: &HashMap<SymbolIdentifier, (FileId, u64)>,
        symbol: &SymbolIdentifier,
    ) -> Option<(FileId, u64)> {
        let held = project.get(symbol).copied();
        let Some(library) = self.library_declaration(*symbol) else {
            return held;
        };
        let Some(held) = held else {
            return Some(library);
        };

        let (earlier, later) = if held.0 < library.0 { (held, library) } else { (library, held) };
        let keeps_later =
            [false, true].into_iter().any(|is_function| self.kept_file(symbol.0, is_function) == Some(later.0));

        Some(if keeps_later { later } else { earlier })
    }

    /// The declaration `symbol` names in the library's codex, as a build of the codex's declarations in file order
    /// would hold it.
    fn library_declaration(&self, symbol: SymbolIdentifier) -> Option<(FileId, u64)> {
        let metadata = &self.library.as_ref()?.metadata;
        let (name, member) = symbol;
        let class_like = metadata
            .get_class_like(name)
            .map(|class| class.span.file_id)
            .or_else(|| metadata.get_constant(name).map(|constant| constant.span.file_id));
        let function = metadata.get_function(name).map(|function| function.span.file_id);
        let mut found: Vec<(FileId, u64)> = Vec::with_capacity(2);
        for (file_id, is_function) in [(class_like, false), (function, true)] {
            let Some(file_id) = file_id else {
                continue;
            };
            let Some(signature) = metadata.file_signatures.get(&file_id) else {
                continue;
            };
            let replaces = self.kept_file(name, is_function) == Some(file_id);
            let mut nodes =
                signature.ast_nodes.iter().filter(|node| node.name == name && node.is_function == is_function);
            let Some(node) = (if replaces { nodes.next_back() } else { nodes.next() }) else {
                continue;
            };
            if member.is_empty() {
                found.push((file_id, node.signature_hash));
                continue;
            }

            let mut members = node.children.iter().filter(|child| self.member_key(name, child) == member);
            if let Some(child) = if replaces { members.next_back() } else { members.next() } {
                found.push((file_id, child.signature_hash));
            }
        }
        found.sort_unstable_by_key(|(file_id, _)| *file_id);
        let (first, second) = (found.first().copied()?, found.get(1).copied());
        match second {
            Some(second)
                if [false, true].into_iter().any(|is_function| self.kept_file(name, is_function) == Some(second.0)) =>
            {
                Some(second)
            }
            _ => Some(first),
        }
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
            let Some(origin) = origin_file(self, &reads.declarations, origin) else {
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
            [(class, target.1), (self.codebase.class_key(class), target.1)].into_iter().find_map(|member| {
                self.declaration(declarations, &member).map(|(file_id, hash)| (member, file_id, hash))
            })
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
        if !self.is_source(file) {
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
            let Some(file) = self.database.get(file_id).ok().filter(|file| self.is_source(file)) else {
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
                self.count(|work| work.summaries_read += unread);
                let read: Vec<&Arc<[EffectSummary]>> =
                    states.par_iter().map(|(_, state)| state.effect_summaries.read(objects)).collect();
                let names: Vec<SummaryName> = states
                    .iter()
                    .zip(&read)
                    .flat_map(|((_, state), summaries)| {
                        let file = *state.effect_summaries.id.as_bytes();
                        (0..).take(summaries.len()).map(move |at| (file, at))
                    })
                    .collect();
                let summaries: Vec<&EffectSummary> = read.into_iter().flat_map(|summaries| summaries.iter()).collect();
                let mut held = self.solved_groups.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let stored = held.take().or_else(|| {
                    let store = store.as_ref()?;

                    store.objects.read_blob(store.effect_groups?).ok().map(Arc::from)
                });
                // An answer that doesn't read is solved again.
                let previous: SolvedGroups = stored
                    .and_then(|bytes| bincode::serde::decode_from_slice(&bytes, bincode::config::standard()).ok())
                    .map_or_else(SolvedGroups::default, |(groups, _)| groups);
                let (effects, next, solved) = Effects::solve_changed(
                    &self.codebase,
                    &summaries,
                    &names,
                    self.library.as_deref().map(|library| -> &dyn LibrarySummaries { library }),
                    previous,
                );
                // Held as the bytes the store writes, a tenth of what the answers take decoded.
                *held = super::encode(&next).ok().map(Arc::from);
                self.count(|work| {
                    work.solves += 1;
                    work.groups_solved += solved;
                });
                (name, effects)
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
        let lowered = self.lowered_library_forms(refusing, |_| true)?;

        Ok(self.inline_forms(lowered))
    }

    /// The standard library's codex, which `mago compile` writes when it compiles the library's own package.
    ///
    /// It holds the scan of the library's files, each method's return as the analysis of its body gave it, what each of
    /// the library's bodies does by itself, and the inline forms of the library files `compile` lowers and doesn't
    /// refuse, by `refusing` as `compile` takes it, in name order. `compiled` is what the compile of the library's
    /// package recorded: a file it holds gives its forms, and its translation while that holds, and `compiled` keeps the
    /// translations this makes.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, or when re-analyzing a library file fails.
    pub fn library_codex(
        &mut self,
        compiled: &mut CompiledFiles,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<LibraryCodex, OrchestratorError> {
        let mut forms =
            self.lowered_library_forms(refusing, |file| !compiled.files.contains_key(file.name.as_ref()))?;
        forms.extend(compiled.files.values().flat_map(|stored| stored.file.forms.iter().cloned()));
        forms.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        let mut metadata = self.library_scan()?;
        for (key, method) in metadata.function_likes.iter_mut() {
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

        let translations = self.library_translations(compiled)?.into_iter().map(Arc::new).collect();

        Ok(LibraryCodex::new(metadata, effect_summaries, forms, translations))
    }

    /// The Lean translation of each standard library file, in name order, with every declaration a project's law may
    /// reach: each of the library's class-likes and each of their methods and properties, and all they reach.
    fn library_translations(&self, compiled: &mut CompiledFiles) -> Result<Vec<Translation>, OrchestratorError> {
        let files = self.sharp_files();
        let library: Vec<&Arc<File>> = files.iter().filter(|file| file.is_standard_library).collect();
        let ids: HashSet<FileId> = library.iter().map(|file| file.id).collect();
        let reach =
            Reach::reaching_files(&self.codebase, &self.native_symbol_references, |file_id| ids.contains(&file_id));
        let (errors, _) = self.errors(|issues| issues);
        let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let read = self.read_of_other_files(&library)?;
        let key = |compiled: &CompiledFiles, file: &File| {
            let mut bytes = compiled.files.get(file.name.as_ref())?.file.key.to_vec();
            bytes.extend(read.get(&file.id).into_iter().flatten());

            ObjectId::of_blob(&bytes).as_bytes().first_chunk::<16>().copied()
        };
        let held: Vec<Option<Translation>> = library
            .iter()
            .map(|file| {
                let key = key(compiled, file)?;
                let held = compiled.library_translations.get(file.name.as_ref()).filter(|held| held.key == key)?;
                let translation = held.read()?;

                (reach.answers(translation.asked(), &self.codebase) == held.answers).then_some(translation)
            })
            .collect();
        let stale: Vec<&Arc<File>> =
            library.iter().zip(&held).filter(|(_, held)| held.is_none()).map(|(file, _)| *file).collect();
        let made = self.checked_all(
            &stale,
            &InlineForms::default(),
            &errors,
            self.effects(),
            session.as_ref(),
            |checked, _, _| translate(checked, &reach, &self.codebase),
        )?;
        let mut made = stale.iter().zip(made);
        let translations = held.into_iter().filter_map(|held| {
            held.or_else(|| {
                let (file, translation) = made.next()?;
                let translation = translation.ok()?;
                if let Some(key) = key(compiled, file) {
                    let answers = reach.answers(translation.asked(), &self.codebase);
                    let stored = StoredTranslation::of(key, answers, &translation);
                    compiled.library_translations.extend(stored.map(|stored| (file.name.to_vec(), stored)));
                }

                Some(translation)
            })
        });

        Ok(translations.collect())
    }

    /// What each of `files` reads of other files, by its references: for each symbol it names, the declarations of the
    /// files that declare it, and what its body says to a caller, a return type or an assertion taken from the body. A
    /// file that names none is not held.
    fn read_of_other_files(&self, files: &[&Arc<File>]) -> Result<HashMap<FileId, Vec<u8>>, OrchestratorError> {
        let named: HashMap<Word, FileId> = files.iter().map(|file| (word(&file.name), file.id)).collect();
        let taken: HashSet<FileId> = named.values().copied().collect();
        let declared_in = |(class, member): SymbolIdentifier| {
            if class.is_empty() {
                let constant = || Some(self.codebase.get_constant(member)?.span.file_id);

                self.codebase.get_function(member).map(|function| function.span.file_id).or_else(constant)
            } else {
                self.codebase.get_class_like(class).map(|class| class.span.file_id)
            }
        };
        let mut targets: HashMap<FileId, HashSet<SymbolIdentifier>> = HashMap::default();
        self.native_symbol_references.for_each_reference(|origin, target, _| {
            let file = match origin {
                ReferenceOrigin::Symbol(source) => declared_in(source),
                ReferenceOrigin::File(name) => named.get(&name).copied(),
            };
            if let Some(file) = file.filter(|file| taken.contains(file)) {
                targets.entry(file).or_default().insert(target);
            }
        });

        let mut facts: HashMap<SymbolIdentifier, Vec<u8>> = HashMap::default();
        let mut read = HashMap::default();
        for (file, targets) in targets {
            let mut said = Vec::with_capacity(targets.len());
            for target in targets {
                let fact = match facts.entry(target) {
                    Entry::Occupied(held) => held.into_mut(),
                    Entry::Vacant(empty) => empty.insert(self.said_of(target, declared_in(target))?),
                };
                said.push(fact.clone());
            }
            said.sort_unstable();
            read.insert(file, ObjectId::of_blob(&said.concat()).as_bytes().to_vec());
        }

        Ok(read)
    }

    /// What `symbol`, declared in the file `declared`, says to a file that names it.
    fn said_of(&self, symbol: SymbolIdentifier, declared: Option<FileId>) -> Result<Vec<u8>, OrchestratorError> {
        let (class, member) = symbol;
        let mut said = [class.as_bytes(), b"::", member.as_bytes()].concat();
        let mut files: Vec<FileId> = declared.into_iter().collect();
        if let Some(class) = self.codebase.get_class_like(class).filter(|_| !class.is_empty()) {
            let parents = class.all_parent_classes.iter().chain(class.all_parent_interfaces.iter());
            files.extend(
                parents
                    .chain(class.used_traits.iter())
                    .filter_map(|parent| Some(self.codebase.get_class_like(*parent)?.span.file_id)),
            );
        }
        files.sort_unstable();
        for file in files {
            if let Some(signature) = self.codebase.file_signatures.get(&file) {
                said.extend(unit::declarations_hash(signature));
            }
        }
        let function = if class.is_empty() {
            self.codebase.get_function(member)
        } else {
            self.codebase.get_declaring_method(class, member)
        };
        if let Some(function) = function {
            let returned = function.return_from_body.as_ref().and(function.return_type_metadata.as_ref());
            let asserted = (&function.assertions, &function.if_true_assertions, &function.if_false_assertions);
            let entry = bincode::serde::encode_to_vec((returned, asserted), bincode::config::standard());
            said.extend(entry.map_err(|error| {
                OrchestratorError::General(format!("What a library method says does not encode: {error}."))
            })?);
        }

        Ok(said)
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

    /// `forms`, with the inline forms of the standard library's codex behind them, which a lowering reads as it asks for
    /// them.
    fn inline_forms(&self, forms: Vec<(Vec<u8>, InlineForm)>) -> InlineForms {
        let forms: InlineForms = forms.into_iter().collect();
        match &self.library {
            Some(library) => forms.with_library(Arc::clone(library) as Arc<dyn LibraryForms>),
            None => forms,
        }
    }

    /// The inline forms of `library`'s files, lowered with no form to inline, whose body is one call of an engine
    /// function on the member's own receiver and parameters, as [`InlineForm::is_engine_call`] says: the forms a
    /// library file inlines. A file `errors` refuses gives none.
    fn engine_call_forms(
        &self,
        library: &[&Arc<File>],
        errors: &HashMap<FileId, IssueCollection>,
        effects: &Effects,
        session: Option<&ExternalAnalysisSession>,
    ) -> Result<Vec<(Vec<u8>, InlineForm)>, OrchestratorError> {
        let forms = self.checked_all(library, &InlineForms::default(), errors, effects, session, |checked, _, _| {
            inline_forms(checked)
        })?;

        Ok(forms.into_iter().filter_map(Result::ok).flatten().filter(|(_, form)| form.is_engine_call()).collect())
    }

    /// The inline forms of the standard library files that `taken` holds, which [`Self::compile`] lowers and doesn't
    /// refuse, by `refusing`.
    fn lowered_library_forms(
        &self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
        taken: impl Fn(&File) -> bool,
    ) -> Result<Vec<(Vec<u8>, InlineForm)>, OrchestratorError> {
        if !self.initialized {
            return Err(OrchestratorError::General(
                "analyze() must be called before standard_library_forms()".to_string(),
            ));
        }

        let files = self.sharp_files();
        let library: Vec<&Arc<File>> = files.iter().filter(|file| file.is_standard_library && taken(file)).collect();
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

    /// Every issue the analysis the service holds keeps, the refusals of its checked laws included, as the report
    /// over it prints them. Read right after a restore, they are the issues of the saved project, those its extension
    /// hosts gave included.
    pub fn kept_issues(&mut self) -> IssueCollection {
        let mut issues = self.issues_over(self.hosted.as_ref());
        self.checked_laws.read();
        issues.extend(self.checked_laws.held.values().flat_map(|checked| checked.refusals.iter().cloned()));

        issues
    }

    /// The issues that refuse the laws of the last analysis, as [`Self::compile`]'s `check` reports them.
    ///
    /// They are what `check` reports of the laws of the workspace's own files, each in the file that states its law.
    /// A law file's last check holds until it or a file its laws reach is analyzed again, so only the law files with no
    /// check that holds, and that `in_scope` holds or whose laws reach a file it holds, are checked: each PHP# file
    /// their laws reach is translated, a package's too, as `compile` translates it, but a file with an error the
    /// analysis reported, as `compile` leaves a file its errors refuse, so a law that reaches one is refused for it.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet, or when re-analyzing a file fails.
    pub fn law_refusals(
        &mut self,
        in_scope: impl Fn(FileId) -> bool,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
    ) -> Result<HashMap<FileId, IssueCollection>, OrchestratorError> {
        if !self.initialized {
            return Err(OrchestratorError::General("analyze() must be called before law_refusals()".to_string()));
        }
        let laws = Phase::start("laws");
        let reach = self.reach(self.declarations_name());
        let (law_files, _) = self.law_reach(&reach);
        self.checked_laws.read();
        let before = self.checked_laws.held.len();
        self.checked_laws.held.retain(|law_file, _| law_files.contains(law_file));
        let held = law_files.len();
        let unchecked: Vec<FileId> = law_files
            .into_iter()
            .filter(|law_file| !self.checked_laws.held.contains_key(law_file))
            .filter(|law_file| in_scope(*law_file) || reach.files(*law_file).iter().any(|file| in_scope(*file)))
            .collect();
        if !unchecked.is_empty() || self.checked_laws.held.len() != before {
            self.checked_laws.reach = None;
        }
        self.count(|work| work.checked_law_files.extend(unchecked.iter().copied()));
        tracing::debug!("Checked the laws of {} of {held} law files.", unchecked.len());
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
            let mut refused = check(translations, &reach, &errored)
                .map_err(|error| OrchestratorError::General(format!("The laws could not be checked: {error}.")))?;
            for law_file in unchecked {
                let refusals = refused.remove(&law_file).unwrap_or_default();
                self.checked_laws.held.insert(law_file, CheckedLaw::new(refusals, &reach, law_file));
            }
        }
        laws.end();

        Ok(self
            .checked_laws
            .held
            .iter()
            .filter(|(_, checked)| !checked.refusals.is_empty())
            .map(|(law_file, checked)| (*law_file, checked.refusals.clone()))
            .collect())
    }

    /// Forgets each law file's check that the last pass made stale: one whose law file, or a file its laws reached, it
    /// analyzed again.
    pub(super) fn forget_checked_laws(&mut self) {
        self.checked_laws.forget(&self.analyzed_files, &HashSet::default());
        self.file_rows.forget_answers(&self.analyzed_files);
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

    /// The PHP# files [`Self::compile`] lowers, the workspace's own, in file name order, or those of them
    /// [`Self::set_lowering_files`] names.
    fn sharp_files(&self) -> Vec<Arc<File>> {
        let mut files: Vec<Arc<File>> = self
            .database
            .files()
            .filter(|file| file.file_type == FileType::Host && Dialect::of(file).is_sharp())
            .filter(|file| self.lowering_files.as_ref().is_none_or(|lowering| lowering.contains(&file.id)))
            .collect();
        files.sort_unstable_by(|a, b| a.name.cmp(&b.name));

        files
    }

    /// What `output` makes of each file of `selected`, checked, and of the codebase it was checked in, or the errors
    /// that refuse the file.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran yet or when re-analyzing a file fails.
    pub fn checked_programs<T>(
        &self,
        selected: impl Fn(&File) -> bool,
        output: impl Fn(&CheckedProgram<'_>, &CodebaseMetadata) -> T + Sync,
    ) -> Result<Vec<Result<T, IssueCollection>>, OrchestratorError>
    where
        T: Send,
    {
        if !self.initialized {
            return Err(OrchestratorError::General("analyze() must be called before checked_programs()".to_string()));
        }

        let sharp = self.sharp_files();
        let files: Vec<&Arc<File>> = sharp.iter().filter(|file| selected(file)).collect();
        let (errors, _) = self.errors(|issues| issues);
        let effects = self.effects_over(self.declarations_name());
        let session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let forms = InlineForms::default();

        self.checked_all(&files, &forms, &errors, effects, session.as_ref(), |checked, _, _| {
            output(checked, &self.codebase)
        })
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
        let lowered = self.checked_all(
            files,
            forms,
            errors,
            effects,
            session,
            |checked, namespace_classes, reaches_extension| {
                let unit = lower(checked);
                if !unit.refusals().is_empty() {
                    return Err(IssueCollection::from(unit.refusals().to_vec()));
                }
                let forms = if checked.file().is_standard_library { inline_forms(checked) } else { Vec::new() };

                Ok((
                    LoweredUnit { unit, forms, namespace_classes, reaches_extension },
                    translate(checked, reach, &self.codebase),
                ))
            },
        )?;

        Ok(lowered.into_iter().map(Result::flatten).collect())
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
    /// The plain PHP Composer's autoload maps of the workspace lead to.
    fn packages(&self) -> Packages {
        // A workspace file's name is its path from the workspace.
        let workspace: PathBuf = self
            .database
            .files()
            .find_map(|file| {
                let path = file.path.as_ref()?;
                let depth = file.name.split(|&byte| byte == b'/').count();

                (file.file_type == FileType::Host).then(|| path.ancestors().nth(depth).map(PathBuf::from))?
            })
            .unwrap_or_default();
        // A project with no `composer.json`, or one that can't be read, has no plain PHP to load.
        let autoload = vendor_folder(&workspace).ok().and_then(|vendor| Autoload::read(&vendor).ok()).flatten();

        Packages(autoload, workspace)
    }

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
        let tests = self.runtime_tests.get_or_init(|| {
            let all: Vec<Arc<File>> = self.database.files().collect();

            self.file_rows.retain(|name| self.database.get(&FileId::new(name)).is_ok());
            let tests = runtime_tests(
                all.iter().map(AsRef::as_ref),
                |file| self.file_rows.of(file),
                |file| self.file_rows.answers(file),
                &self.packages(),
            );
            self.file_rows.keep_answers(&all, &tests);

            tests
        });
        let none = RuntimeTests::default();
        files
            .par_iter()
            .map(|file| {
                let tests = tests.get(&file.id).unwrap_or(&none);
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
                        self.count(|work| {
                            work.analyzed_to_lower.insert(file.id);
                        });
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

                Ok(match check(file, program, names, input, &self.codebase, effects, forms, tests, &issues) {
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
/// says the code isn't PHP#, as `[1, , 2]` and a write to `PHP_INT_MAX` are, an `unevaluated-code` error, after which
/// the analysis reads no further statement of the block, so it types none of their expressions and PHP# compiles none,
/// spec section 7, or a `non-existent-function` error, whose call the analysis types not at all, as `Pdf.missing()`.
fn refuses_lowering(issue: &Issue) -> bool {
    matches!(issue.code.as_deref(), Some(PARSE_ERROR_CODE | SYNTAX_ERROR_CODE | SEMANTICS_ISSUE_CODE))
        || [IssueCode::UnevaluatedCode, IssueCode::NonExistentFunction]
            .iter()
            .any(|code| issue.code.as_deref() == Some(code.as_str()))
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

/// Returns `true` for a loaded file outside `vendor/`, which `composer.lock` stands for, other than the prelude's.
fn is_project_source(file: &File) -> bool {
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
        || !is_project_source(file)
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
            if !service.database.get(file_id).is_ok_and(|file| service.is_source(&file)) {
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
            if service.database.get(&span.file_id).is_ok_and(|file| service.is_source(&file)) {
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
