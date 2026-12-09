use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicU64;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering::Relaxed;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_word::StableMap;
use rayon::prelude::*;

use mago_allocator::LocalArena;
use mago_analyzer::Analyzer;
use mago_analyzer::UseFindings;
use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::analysis_result::LateSymbolReferenceIssueReconciler;
use mago_analyzer::artifacts::AnalysisArtifacts;
use mago_analyzer::artifacts::CallTarget;
use mago_analyzer::artifacts::LoweringInput;
use mago_analyzer::effects::EffectSummary;
use mago_analyzer::effects::Effects;
use mago_analyzer::external::AFTER_FILE_ANALYSIS_BATCH_SIZE;
use mago_analyzer::external::ClassLogs;
use mago_analyzer::external::CodebaseScanFile;
use mago_analyzer::external::CodebaseScanPlan;
use mago_analyzer::external::DeclarationRefinement;
use mago_analyzer::external::ExtensionReads;
use mago_analyzer::external::ExternalAnalysisSession;
use mago_analyzer::external::ExternalAnalyzerError;
use mago_analyzer::external::FileAnalysisSnapshot;
use mago_analyzer::external::FileReads;
use mago_analyzer::external::Listing;
use mago_analyzer::external::SessionReads;
use mago_analyzer::external::StoredCodebaseScanFile;
use mago_analyzer::external::SymbolRead;
use mago_analyzer::external::apply_refinements;
use mago_analyzer::external::change_fingerprint;
use mago_analyzer::external::read_answer;
use mago_analyzer::is_collection_member;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
#[cfg(not(target_arch = "wasm32"))]
use mago_analyzer::telemetry as analyzer_telemetry;
use mago_analyzer::too_wide_members;
use mago_analyzer::unused_classes;
use mago_codex::diff::CodebaseDiff;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::CodebaseEntries;
use mago_codex::metadata::CodebaseEntryKeys;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::CodebaseParts;
use mago_codex::metadata::decode_part;
use mago_codex::metadata::r#extern::ExternMetadata;
use mago_codex::metadata::r#extern::ExternNamespaceMetadata;
use mago_codex::metadata::r#extern::extern_namespace_classes;
use mago_codex::metadata::shared::Shared;
use mago_codex::metadata::ttype::TypeMetadata;
use mago_codex::populator::populate_codebase;
use mago_codex::populator::populate_codebase_targeted;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::reference::SymbolReferenceParts;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_codex::scanner::var_tag_class_likes;
use mago_codex::signature::DefSignatureNode;
use mago_codex::signature::FileSignature;
use mago_codex::signature_builder;
use mago_codex::symbol::SymbolIdentifier;
use mago_codex::ttype::TType;
use mago_codex::ttype::TypeRef;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::reference::TReference;
use mago_codex::ttype::template::GenericTemplate;
use mago_database::DatabaseReader;
use mago_database::ReadDatabase;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::file::FolderNamespace;
use mago_database::loader::Status;
use mago_database::membership::CanonicalFolders;
use mago_names::ResolvedNames;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_objects::Batch;
use mago_objects::Kind;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::Tree;
use mago_php_version::PHPVersion;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_semantics::SemanticsChecker;
use mago_semantics::drop_follow_on_issues;
use mago_sharp_bridge::unit;
#[cfg(not(target_arch = "wasm32"))]
use mago_sharp_lean::Reach;
use mago_syntax::dialect::Dialect;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_word::Word;
use mago_word::WordSet;

use self::codex::LibraryCodex;
use crate::Autoloader;
use crate::error::OrchestratorError;
use crate::progress::ProgressBarTheme;
use crate::progress::create_progress_bar;
use crate::progress::remove_progress_bar;
use crate::service::body_return::resolve_body_returns;
use crate::service::phase::Phase;
#[cfg(not(target_arch = "wasm32"))]
use crate::service::telemetry::HangWatcher;
#[cfg(not(target_arch = "wasm32"))]
use crate::service::telemetry::SlowestFiles;

pub mod codex;
#[cfg(not(target_arch = "wasm32"))]
pub mod compile;

/// A file's scan in a recheck, with the names it would resolve to a class of its namespace, and the class-likes it
/// reached.
type IncrementalScan<Snapshot> = ((FileId, CodebaseMetadata, Snapshot, Vec<mago_word::Word>), WordSet);

/// The first field of a [`FileState`], which is all [`saved_call_targets`] reads of the state a part stores.
#[derive(serde::Deserialize)]
struct StateHead {
    content_hash: [u8; 16],
}

/// Per-file cached state for incremental analysis, which the service holds as a [`Shared`] entry, so a store sees which
/// file's state a write replaced, as it sees a codebase entry's.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FileState {
    content_hash: [u8; 16],
    /// What each PHP# call of the file runs, by the call's range in order, as the file's last analysis resolved it,
    /// once no `lowering_input` holds it: until then that input's map is the one copy. The file's part holds it apart
    /// from the state, as [`WrittenCallTargets`] writes it.
    #[serde(skip)]
    call_targets: CallTargets,
    entry_keys: CodebaseEntryKeys,
    unreconciled_analysis_issues: IssueCollection,
    analysis_issues: IssueCollection,
    /// The file's parse errors, which `analysis_issues` holds too, and which are all a scan reports of the file, so a
    /// scan from an analysis's state reports what a scan from scratch does.
    parse_issues: IssueCollection,
    codebase_issues: IssueCollection,
    late_symbol_references: SymbolReferences,
    /// What the file's analysis read from the codebase, kept apart from the references it contributes: a read only
    /// decides when the file is analyzed again.
    reads: AnalysisReads,
    /// What each PHP# body of the file does by itself. The effects solve reads the summaries of every file, so an
    /// unchanged file's getter sees a changed callee without being analyzed again.
    effect_summaries: EffectSummaries,
    /// The issues in the file of the last run's project passes, which read every file: the effect rules' solve and the
    /// too-wide warning.
    project_issues: IssueCollection,
    /// The errors the analysis found in a package's PHP# file, which it only summarizes: they stay out of the report,
    /// and refuse a law that reaches the file, as a compile refuses the file for them.
    package_errors: IssueCollection,
    /// What the last analysis gave the lowering of the file, a PHP# file, when the service keeps lowering inputs and
    /// that analysis ran from scratch. An incremental analysis skips the methods it keeps, so it gives none, and the
    /// service's persisted state holds none.
    #[serde(skip)]
    lowering_input: Option<LoweringInput>,
    /// Whether the code of the file `lowering_input` holds the analysis of reaches a PHP# extension member.
    reaches_extension: bool,
    named_namespace_classes: Vec<mago_word::Word>,
    /// Each class-like the file's own scan declares, by its name as written and whether it is PHP#, whether or not the
    /// codebase keeps its declaration of the name, so an edit finds the class-likes that win over a default one as an
    /// analysis from scratch finds them, spec section 23.
    declared_class_likes: Vec<(Word, bool)>,
    /// Each class-like a written bound of the file's PHP# class-likes and function-likes names, in lowercase, as the
    /// file's own scan writes it, so an edit that declares one of them finds the file's refused bounds from this
    /// state alone, spec section 11.
    named_in_bounds: Vec<Word>,
}

/// A file's effect summaries, which a store keeps as a blob of their own, outside the file's part, so a state the store
/// gives holds their blob's ID alone until the effects are solved again and read them. Two compare by that ID, the
/// hash of their bytes.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(from = "[u8; 32]", into = "[u8; 32]")]
struct EffectSummaries {
    id: ObjectId,
    held: OnceLock<Arc<[EffectSummary]>>,
}

impl EffectSummaries {
    /// `summaries`, held, named by the ID of their blob.
    fn of(summaries: Vec<EffectSummary>) -> Self {
        let id = ObjectId::of_blob(&summaries_blob(&summaries));

        Self { id, held: OnceLock::from(Arc::from(summaries)) }
    }

    /// The summaries, which a state the store gave reads from `store`, the store that gave it, the first time.
    ///
    /// # Panics
    ///
    /// Panics when the store no longer holds a readable blob of the summaries, which every analysis it gave names.
    fn read(&self, store: Option<&Objects>) -> &Arc<[EffectSummary]> {
        self.held.get_or_init(|| {
            let bytes = store.map_or_else(
                || Err(std::io::Error::other("no store gave the state")),
                |store| store.read_blob(self.id),
            );
            let decoded = bytes.map_err(|error| error.to_string()).and_then(|bytes| {
                bincode::serde::decode_from_slice::<Vec<EffectSummary>, _>(&bytes, bincode::config::standard())
                    .map_err(|error| error.to_string())
            });
            let mut summaries = match decoded {
                Ok((summaries, _)) => summaries,
                Err(error) => panic!("The effect summaries {} of the stored analysis can't be read: {error}.", self.id),
            };
            EffectSummary::share_file_context(&mut summaries);

            Arc::from(summaries)
        })
    }
}

impl PartialEq for EffectSummaries {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl From<[u8; 32]> for EffectSummaries {
    fn from(id: [u8; 32]) -> Self {
        Self { id: ObjectId::from_bytes(id), held: OnceLock::new() }
    }
}

impl From<EffectSummaries> for [u8; 32] {
    fn from(summaries: EffectSummaries) -> Self {
        *summaries.id.as_bytes()
    }
}

/// Writes into `batch` the blob of each of `summaries`, every file's effect summaries an analysis's tree names, that
/// `stored` doesn't name, the [`EFFECT_SUMMARIES`] tree of the store the batch writes into with the blobs it names, and
/// that tree, unless `stored` is it, and gives the tree's ID and the blobs it names. Summaries the service never read
/// are copied from `source`, the store it last stored them in or restored them from.
fn store_summaries(
    summaries: Vec<EffectSummaries>,
    batch: &Batch<'_>,
    stored: Option<&(ObjectId, HashSet<ObjectId>)>,
    source: Option<&Objects>,
) -> Result<(ObjectId, HashSet<ObjectId>), OrchestratorError> {
    let mut unique: HashMap<ObjectId, EffectSummaries> = HashMap::default();
    for file_summaries in summaries {
        unique.entry(file_summaries.id).or_insert(file_summaries);
    }
    let named: HashSet<ObjectId> = unique.keys().copied().collect();
    if let Some((tree, stored)) = stored
        && *stored == named
    {
        return Ok((*tree, named));
    }
    unique.into_par_iter().filter(|(id, _)| !stored.is_some_and(|(_, stored)| stored.contains(id))).try_for_each(
        |(id, file_summaries)| {
            let bytes = match (file_summaries.held.get(), source) {
                (Some(summaries), _) => summaries_blob(summaries),
                (None, Some(source)) => source.read_blob(id).map_err(not_stored)?,
                (None, None) => {
                    return Err(OrchestratorError::General(format!(
                        "The state of the analysis can't be stored: no store holds the effect summaries {id}."
                    )));
                }
            };
            batch.write_blob(&bytes).map_err(not_stored)?;

            Ok(())
        },
    )?;
    let mut tree = Tree::new();
    for id in &named {
        tree.insert(id.to_string(), Kind::Blob, *id);
    }

    Ok((batch.write_tree(&tree).map_err(not_stored)?, named))
}

/// The bytes of the blob of a file's effect summaries `summaries`.
///
/// # Panics
///
/// Panics when they don't encode, which no summary's fields can make them.
fn summaries_blob(summaries: &[EffectSummary]) -> Vec<u8> {
    bincode::serde::encode_to_vec(summaries, bincode::config::standard())
        .unwrap_or_else(|error| panic!("The effect summaries don't encode: {error}."))
}

impl FileState {
    /// Drops the file's lowering input, keeping the call targets it held as the state's compact copy.
    fn release_lowering_input(&mut self) {
        if let Some(input) = self.lowering_input.take() {
            self.call_targets = compact(input.into_call_targets());
        }
    }
}

/// What one file's analysis read from the codebase.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct AnalysisReads {
    /// The sets the file's own analysis read whole, each with the answer it got from the codebase that analysis read.
    listings: StableMap<Listing, u64>,
    /// What the extension callbacks read while Mago analyzed it.
    extension: ExtensionReads,
}

/// What [`IncrementalAnalysisService::persist`] encodes into the [`STATE`] blob of its tree and
/// [`IncrementalAnalysisService::restore`] decodes: the state the last analysis left, so a later run's
/// [`IncrementalAnalysisService::analyze_incremental`] rechecks only what changed since, as watch mode's does. Each part
/// borrows the service's when it encodes, and is owned when it decodes.
#[derive(serde::Serialize, serde::Deserialize)]
struct Persisted<'state> {
    /// The codebase without the parts the tree's other blobs hold: what no file owns and no copy of a codebase shares,
    /// as the derived maps and the prelude's constants.
    codebase: Cow<'state, CodebaseMetadata>,
    pass_reads: Cow<'state, ExtensionReads>,
    codebase_issues: Cow<'state, IssueCollection>,
    lifecycle_issues: Cow<'state, IssueCollection>,
    namespace_classes: Cow<'state, NamespaceClasses>,
    changing_members: Cow<'state, ChangingMembers>,
    extern_namespaces: Cow<'state, ExternNamespaces>,
    declared_returns: Cow<'state, DeclaredReturns>,
    class_logs: Cow<'state, ClassLogs>,
    /// Each selected file's codebase scan, by its file, which the decoded state takes from the database.
    codebase_scan_files: Vec<(FileId, StoredCodebaseScanFile)>,
    refinements: Cow<'state, StableMap<FileId, Vec<DeclarationRefinement>>>,
    /// Each vendor file the autoloader served, which the decoded state takes again, or reads again when it changed.
    autoloaded: ServedFiles,
    /// The name of the analysis whose effects solve the [`EFFECTS`] blob holds, when the tree holds one.
    effects: Option<[u8; 32]>,
    /// The name of the analysis whose law reach the [`REACH`] blob holds, when the tree holds one.
    reach: Option<[u8; 32]>,
    /// The name of the analysis whose use findings the [`USE_FINDINGS`] blob holds, when the tree holds them.
    use_findings: Option<[u8; 32]>,
    /// The name of the analysis whose reached files the [`REACHED_FILES`] tree holds, when the tree holds them.
    reached_files: Option<[u8; 32]>,
}

/// The reference graphs of the state the last analysis left, which [`IncrementalAnalysisService::persist`] encodes into
/// the [`REFERENCES`] blob of its tree, and which a scan-only service's [`IncrementalAnalysisService::restore`] never
/// reads, since a scan analyzes no file.
#[derive(serde::Serialize, serde::Deserialize)]
struct ReferenceGraphs<'state> {
    native: Cow<'state, SymbolReferences>,
    external: Cow<'state, SymbolReferences>,
    late: Cow<'state, SymbolReferences>,
}

impl<'state> ReferenceGraphs<'state> {
    /// The graphs `[native, external, late]` a service holds, borrowed.
    fn of([native, external, late]: [&'state Shared<SymbolReferences>; 3]) -> Self {
        Self { native: Cow::Borrowed(native), external: Cow::Borrowed(external), late: Cow::Borrowed(late) }
    }
}

/// The name of the blob of an analysis's tree that holds its [`Persisted`] state, after the key it was stored under.
const STATE: &[u8] = b"state";

/// The name of the blob of an analysis's tree that holds its [`ReferenceGraphs`].
const REFERENCES: &[u8] = b"references";

/// The name of the tree of an analysis's tree that names the blob of each file's effect summaries, by that blob's ID, so
/// the store keeps each blob a file's state names.
const EFFECT_SUMMARIES: &[u8] = b"effect-summaries";

/// The name of the blob of an analysis's tree that holds the effects solve over the analysis named by the state's
/// `effects`.
const EFFECTS: &[u8] = b"effects";

/// The name of the blob of an analysis's tree that holds the law reach over the analysis named by the state's `reach`.
const REACH: &[u8] = b"reach";

/// The name of the blob of an analysis's tree that holds the findings of the too-wide members and the unused classes
/// over the analysis named by the state's `use_findings`.
const USE_FINDINGS: &[u8] = b"use-findings";

/// The name of the tree of an analysis's tree that holds the files the cascade walk reaches from each file, over the
/// analysis named by the state's `reached_files`.
const REACHED_FILES: &[u8] = b"reached-files";

/// The name of the blob of an analysis's tree that holds the class-likes and function-likes no file owns: the prelude's,
/// the standard library's and those of each vendor file the autoloader served.
const SHARED: &[u8] = b"shared";

/// The name of the blob of an analysis's tree that holds the codebase part of the file `file_id`.
fn part_name(file_id: FileId) -> Vec<u8> {
    format!("{:016x}", file_id.as_u64()).into_bytes()
}

/// What each PHP# call of a file runs, by the call's range, in order of the range, with no spare capacity.
type CallTargets = Box<[((u32, u32), Box<[CallTarget]>)]>;

/// What each PHP# call of a file runs, by the call's range, in order of the range, as [`saved_call_targets`] reads it.
pub type SavedCallTargets = Vec<((u32, u32), Vec<CallTarget>)>;

/// `call_targets` in order of the range, with no spare capacity, as a file's state keeps them once its analysis ends.
fn compact(call_targets: HashMap<(u32, u32), Vec<CallTarget>>) -> CallTargets {
    let mut compact: Vec<_> =
        call_targets.into_iter().map(|(range, targets)| (range, targets.into_boxed_slice())).collect();
    compact.sort_unstable_by_key(|(range, _)| *range);

    compact.into_boxed_slice()
}

/// What each PHP# call of a file runs, as [`IncrementalAnalysisService::persist`] writes it into the file's part: by
/// the call's range in order, and a method of an interface's `Defaults` trait, which holds the interface's default
/// bodies, as the interface's own, since PHP# code never names the trait.
struct WrittenCallTargets<'state> {
    state: &'state FileState,
    codebase: &'state CodebaseMetadata,
}

impl WrittenCallTargets<'_> {
    /// `target` with each method of a `Defaults` trait it names as the interface's own.
    fn written(&self, target: CallTarget) -> CallTarget {
        let declared = |callee: FunctionLikeIdentifier| match callee {
            FunctionLikeIdentifier::Method(class, method) => self
                .codebase
                .get_class_like(class)
                .and_then(|class| self.codebase.get_defaults_interface(class))
                .map_or(callee, |interface| FunctionLikeIdentifier::Method(interface.name, method)),
            callee => callee,
        };

        match target {
            CallTarget::FunctionLike { callee, class } => CallTarget::FunctionLike { callee: declared(callee), class },
            CallTarget::MagicMethod { callee, class, method } => {
                CallTarget::MagicMethod { callee: declared(callee), class, method }
            }
            target => target,
        }
    }
}

impl serde::Serialize for WrittenCallTargets<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeSeq as _;

        // A file a law reaches keeps its lowering input past the compile, so its map, sorted here, is still the one copy.
        let entries: Vec<(&(u32, u32), &[CallTarget])> = match &self.state.lowering_input {
            Some(input) => {
                let mut entries: Vec<_> =
                    input.call_targets().iter().map(|(range, targets)| (range, targets.as_slice())).collect();
                entries.sort_unstable_by_key(|(range, _)| **range);
                entries
            }
            None => self.state.call_targets.iter().map(|(range, targets)| (range, &**targets)).collect(),
        };
        let mut sequence = serializer.serialize_seq(Some(entries.len()))?;
        for (range, targets) in entries {
            sequence.serialize_element(&(range, WrittenTargets { targets, written: self }))?;
        }

        sequence.end()
    }
}

/// The targets of one call, as [`WrittenCallTargets`] writes them.
struct WrittenTargets<'state> {
    targets: &'state [CallTarget],
    written: &'state WrittenCallTargets<'state>,
}

impl serde::Serialize for WrittenTargets<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_seq(self.targets.iter().map(|target| self.written.written(*target)))
    }
}

/// The hash of the file `file`'s bytes, and what each PHP# call of it ran, when the tree `root` last analyzed it.
///
/// `persist` stores both at the start of the file's part, and this decodes nothing else. None when the tree is gone or
/// holds no part for the file, as for a file the analysis never loaded. `file` is the file's name as the analysis's
/// database names it, relative to the workspace.
///
/// # Errors
///
/// Returns [`OrchestratorError`] when the file's part can't be read or decoded.
pub fn saved_call_targets(
    objects: &Objects,
    root: ObjectId,
    file: &str,
) -> Result<Option<([u8; 16], SavedCallTargets)>, OrchestratorError> {
    let not_read = |error: std::io::Error| {
        OrchestratorError::General(format!("The analysis's part of {file} can't be read: {error}."))
    };
    let tree = match objects.read_tree(root) {
        Ok(tree) => tree,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(not_read(error)),
    };
    let Some((_, id)) = tree.get(&part_name(FileId::new(file.as_bytes()))) else {
        return Ok(None);
    };
    let bytes = objects.read_blob(id).map_err(not_read)?;
    let owner = decode_part::<Option<(FileId, SavedCallTargets, Shared<StateHead>)>>(&bytes).map_err(|error| {
        OrchestratorError::General(format!("The analysis's part of {file} does not decode: {error}."))
    })?;

    Ok(owner.map(|(_, call_targets, state)| (state.content_hash, call_targets)))
}

/// The bytes of `value`, as an analysis's tree stores it.
///
/// # Errors
///
/// Returns [`OrchestratorError`] when `value` does not encode.
fn encode(value: &impl serde::Serialize) -> Result<Vec<u8>, OrchestratorError> {
    bincode::serde::encode_to_vec(value, bincode::config::standard())
        .map_err(|error| OrchestratorError::General(format!("The state of the analysis does not encode: {error}.")))
}

/// The bytes of a part's blob, as [`mago_codex::metadata::encode_part`] writes them.
///
/// # Errors
///
/// Returns [`OrchestratorError`] when `part` does not encode.
fn encode_part(part: &impl serde::Serialize) -> Result<Vec<u8>, OrchestratorError> {
    mago_codex::metadata::encode_part(part)
        .map_err(|error| OrchestratorError::General(format!("The state of the analysis does not encode: {error}.")))
}

/// The error of an object of an analysis's tree that `error` kept from being written.
fn not_stored(error: std::io::Error) -> OrchestratorError {
    OrchestratorError::General(format!("The state of the analysis can't be stored: {error}."))
}

/// The name of the blob of an analysis's tree that holds the [`HostedProject`] of the analysis with the extension hosts
/// after the hosts' key, when [`IncrementalAnalysisService::analyze_with_hosts`] laid one over the analysis without them.
const HOSTED: &[u8] = b"hosted";

/// A codebase part an analysis's tree holds, as the service last stored or restored it.
#[derive(Debug)]
struct StoredPart {
    /// The part's blob.
    id: ObjectId,
    /// The state of the part's file, the copy the part held, or none for the [`SHARED`] part, which no file owns.
    state: Option<Shared<FileState>>,
    /// The part's class-likes, their scans and function-likes, each the copy the part held, so a part whose file's
    /// state and copies no write replaced since holds what its blob holds.
    entries: CodebaseEntries,
    /// What the analysis with the extension hosts gave the file apart from `state`, the copy the part held.
    hosted: Option<Shared<HostedFile>>,
    /// The entries of the part as the analysis with the hosts held them, where they hold anything else than `entries`.
    hosted_entries: Option<CodebaseEntries>,
}

impl StoredPart {
    /// Whether the part holds what `state`, the state of its file or none, `entries`, and the hosts' `hosted` and
    /// `hosted_entries` hold now.
    fn holds(
        &self,
        state: Option<&Shared<FileState>>,
        entries: &CodebaseEntries,
        hosted: Option<&Shared<HostedFile>>,
        hosted_entries: Option<&CodebaseEntries>,
    ) -> bool {
        let same_state = match (&self.state, state) {
            (Some(last), Some(state)) => Shared::ptr_eq(last, state),
            (None, None) => true,
            _ => false,
        };
        let same_hosted = match (&self.hosted, hosted) {
            (Some(last), Some(hosted)) => Shared::ptr_eq(last, hosted),
            (None, None) => true,
            _ => false,
        };
        let same_hosted_entries = match (&self.hosted_entries, hosted_entries) {
            (Some(last), Some(entries)) => last.shares_entries_with(entries),
            (None, None) => true,
            _ => false,
        };

        same_state && same_hosted && same_hosted_entries && self.entries.shares_entries_with(entries)
    }
}

/// The store an analysis's tree is in, with the answers of the project-wide queries the tree holds, each by the name of
/// the analysis it answers, as the service last stored or restored it.
#[derive(Debug)]
struct StoredQueries {
    objects: Objects,
    /// The [`EFFECTS`] blob, by the name of the analysis whose solve it holds.
    effects: Option<(ObjectId, ObjectId)>,
    /// The [`REACH`] blob, by the name of the analysis whose law reach it holds.
    reach: Option<(ObjectId, ObjectId)>,
    /// The [`USE_FINDINGS`] blob, by the name of the analysis whose use findings it holds.
    use_findings: Option<(ObjectId, ObjectId)>,
    /// The [`REACHED_FILES`] tree, by the name of the analysis whose reached files it holds.
    reached_files: Option<(ObjectId, ObjectId)>,
    /// The [`EFFECT_SUMMARIES`] tree, and the blob of each file's effect summaries it names.
    summaries: (ObjectId, HashSet<ObjectId>),
}

/// The answer of a project-wide query as a store keeps it: one object of an analysis's tree.
trait StoredAnswer: Sized {
    /// The answer the object `id` of `objects` holds, when it reads.
    fn read(objects: &Objects, id: ObjectId) -> Option<Self>;

    /// Writes the answer into `batch`, unless the store holds it, and gives its object's ID.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when the answer does not encode or a write fails.
    fn write(&self, batch: &Batch<'_>) -> Result<ObjectId, OrchestratorError>;
}

impl StoredQueries {
    /// The answer `stored`, one of the store's answers by the name of its analysis and its object, when it answers the
    /// analysis named `name`, and it reads.
    fn answer<T>(&self, stored: Option<(ObjectId, ObjectId)>, name: ObjectId) -> Option<T>
    where
        T: StoredAnswer,
    {
        let (_, id) = stored.filter(|(stored, _)| *stored == name)?;

        T::read(&self.objects, id)
    }
}

/// The answer the blob `id` of `objects` holds, encoded as [`encode`] encodes it, when it reads.
fn decoded<T>(objects: &Objects, id: ObjectId) -> Option<T>
where
    T: serde::de::DeserializeOwned,
{
    let bytes = objects.read_blob(id).ok()?;
    let (answer, _) = bincode::serde::decode_from_slice(&bytes, bincode::config::standard()).ok()?;
    tracing::debug!("Read the {} stored for the analysis, {} bytes.", std::any::type_name::<T>(), bytes.len());

    Some(answer)
}

#[cfg(not(target_arch = "wasm32"))]
impl StoredAnswer for Reach {
    fn read(objects: &Objects, id: ObjectId) -> Option<Self> {
        decoded(objects, id)
    }

    fn write(&self, batch: &Batch<'_>) -> Result<ObjectId, OrchestratorError> {
        batch.write_blob(&encode(self)?).map_err(not_stored)
    }
}

impl StoredAnswer for Effects {
    fn read(objects: &Objects, id: ObjectId) -> Option<Self> {
        decoded(objects, id)
    }

    fn write(&self, batch: &Batch<'_>) -> Result<ObjectId, OrchestratorError> {
        batch.write_blob(&encode(self)?).map_err(not_stored)
    }
}

impl StoredAnswer for (UseFindings, UseFindings) {
    fn read(objects: &Objects, id: ObjectId) -> Option<Self> {
        decoded(objects, id)
    }

    fn write(&self, batch: &Batch<'_>) -> Result<ObjectId, OrchestratorError> {
        batch.write_blob(&encode(self)?).map_err(not_stored)
    }
}

/// The name of a project-wide query's answer: the hash of `declarations`, the name of every file's declarations, then
/// of `inputs`, the other objects the query reads, so a stored answer stands for an analysis with the same name.
fn query_name(declarations: ObjectId, inputs: &[u8]) -> ObjectId {
    ObjectId::of_blob(&[declarations.as_bytes().as_slice(), inputs].concat())
}

/// The answer of a project-wide query over the reference graphs a run computed or read, with what it answers over:
/// the graphs, native, external and late, the name of the codebase's declarations,
/// [`IncrementalAnalysisService::declarations_name`], and the query's other inputs, which [`Self::name`] names it by
/// beside the graphs' blob.
#[derive(Debug)]
struct Held<T> {
    answer: Arc<T>,
    graphs: [Shared<SymbolReferences>; 3],
    declarations: ObjectId,
    inputs: Vec<u8>,
}

impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        Self {
            answer: Arc::clone(&self.answer),
            graphs: self.graphs.clone(),
            declarations: self.declarations,
            inputs: self.inputs.clone(),
        }
    }
}

impl<T> Held<T> {
    /// Whether the answer is the one over `graphs`, native, external and late, the copies a write left, the
    /// declarations named `declarations` and the other inputs `inputs`.
    fn answers(&self, graphs: [&Shared<SymbolReferences>; 3], declarations: ObjectId, inputs: &[u8]) -> bool {
        self.declarations == declarations
            && self.inputs == inputs
            && self.graphs.iter().zip(graphs).all(|(answered, graph)| Shared::ptr_eq(answered, graph))
    }
}

/// The name of a query's answer over the declarations named `declarations`, the reference graphs stored as the blob
/// `references` and the other inputs `inputs`.
fn answer_name(declarations: ObjectId, references: ObjectId, inputs: &[u8]) -> ObjectId {
    query_name(declarations, &[references.as_bytes().as_slice(), inputs].concat())
}

/// The bytes of each of `files`, in order, as a query's name holds them.
#[allow(clippy::little_endian_bytes)]
fn file_ids(files: &[FileId]) -> Vec<u8> {
    files.iter().flat_map(|file| file.as_u64().to_le_bytes()).collect()
}

/// The [`REFERENCES`] blob of an analysis's tree, as the service last stored or restored it.
#[derive(Debug)]
struct StoredReferences {
    /// The blob.
    id: ObjectId,
    /// The native, external and late reference graphs, each the copy the blob holds.
    graphs: [Shared<SymbolReferences>; 3],
}

impl StoredReferences {
    /// Whether the blob holds `graphs`, the native, external and late graphs, as no write replaced a copy it holds.
    fn holds(&self, graphs: [&Shared<SymbolReferences>; 3]) -> bool {
        self.graphs.iter().zip(graphs).all(|(stored, graph)| Shared::ptr_eq(stored, graph))
    }
}

/// `references`, a pass's graph, as the copy `previous` when it equals that, so a store that holds the copy still holds
/// the graph.
fn kept_when_equal(previous: Shared<SymbolReferences>, references: SymbolReferences) -> Shared<SymbolReferences> {
    if *previous == references { previous } else { Shared::new(references) }
}

/// What a codebase part's blob holds: the ID of the file that owns the part, the call targets and the state of the file,
/// with what the analysis with the extension hosts gave the file apart from that state, or none for the [`SHARED`]
/// part, then the part itself, and the part as the analysis with the hosts holds it, where it holds anything else. The
/// file's state starts with its `content_hash`, which a [`StateHead`] reads from the state's stored bytes, so
/// [`saved_call_targets`] decodes the call targets and that hash alone.
type PartBlob = (
    Option<(FileId, CallTargets, Shared<FileState>, Option<Shared<HostedFile>>)>,
    CodebaseMetadata,
    Option<CodebaseMetadata>,
);

/// The return each method that takes its return from its body declares, by its class's name and its own, as its file's
/// last scan gave it.
type DeclaredReturns = StableMap<(Word, Word), Option<TypeMetadata>>;

/// What the analysis with the extension hosts gave a file apart from what the analysis without them gave it: each field
/// of its state the hosts' run left otherwise, and none where the two runs agree, so a file the hosts change nothing in
/// holds none twice. The project-wide passes' issues are never apart: only the analysis without the hosts runs those
/// passes, and the hosts' analysis takes their issues from it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct HostedFile {
    content_hash: Option<[u8; 16]>,
    entry_keys: Option<CodebaseEntryKeys>,
    unreconciled_analysis_issues: Option<IssueCollection>,
    analysis_issues: Option<IssueCollection>,
    parse_issues: Option<IssueCollection>,
    codebase_issues: Option<IssueCollection>,
    late_symbol_references: Option<SymbolReferences>,
    reads: Option<AnalysisReads>,
    effect_summaries: Option<EffectSummaries>,
    package_errors: Option<IssueCollection>,
    reaches_extension: Option<bool>,
    named_namespace_classes: Option<Vec<Word>>,
    declared_class_likes: Option<Vec<(Word, bool)>>,
    named_in_bounds: Option<Vec<Word>>,
}

impl HostedFile {
    /// What `hosted`, a file's state from the analysis with the hosts, holds apart from `plain`, its state from the
    /// analysis without them, or none when the two agree.
    fn between(plain: &FileState, hosted: &FileState) -> Option<Self> {
        fn differing<T>(plain: &T, hosted: &T) -> Option<T>
        where
            T: PartialEq + Clone,
        {
            (plain != hosted).then(|| hosted.clone())
        }
        let file = Self {
            content_hash: differing(&plain.content_hash, &hosted.content_hash),
            entry_keys: differing(&plain.entry_keys, &hosted.entry_keys),
            unreconciled_analysis_issues: differing(
                &plain.unreconciled_analysis_issues,
                &hosted.unreconciled_analysis_issues,
            ),
            analysis_issues: differing(&plain.analysis_issues, &hosted.analysis_issues),
            parse_issues: differing(&plain.parse_issues, &hosted.parse_issues),
            codebase_issues: differing(&plain.codebase_issues, &hosted.codebase_issues),
            late_symbol_references: differing(&plain.late_symbol_references, &hosted.late_symbol_references),
            reads: differing(&plain.reads, &hosted.reads),
            effect_summaries: differing(&plain.effect_summaries, &hosted.effect_summaries),
            package_errors: differing(&plain.package_errors, &hosted.package_errors),
            reaches_extension: differing(&plain.reaches_extension, &hosted.reaches_extension),
            named_namespace_classes: differing(&plain.named_namespace_classes, &hosted.named_namespace_classes),
            declared_class_likes: differing(&plain.declared_class_likes, &hosted.declared_class_likes),
            named_in_bounds: differing(&plain.named_in_bounds, &hosted.named_in_bounds),
        };

        (file != Self::default()).then_some(file)
    }

    /// Writes what this holds into `state`, the file's state from the analysis without the hosts, so it is the file's
    /// state from the analysis with them.
    fn lay_over(&self, state: &mut FileState) {
        fn set<T>(field: &mut T, hosted: Option<&T>)
        where
            T: Clone,
        {
            if let Some(hosted) = hosted {
                *field = hosted.clone();
            }
        }
        set(&mut state.content_hash, self.content_hash.as_ref());
        set(&mut state.entry_keys, self.entry_keys.as_ref());
        set(&mut state.unreconciled_analysis_issues, self.unreconciled_analysis_issues.as_ref());
        set(&mut state.analysis_issues, self.analysis_issues.as_ref());
        set(&mut state.parse_issues, self.parse_issues.as_ref());
        set(&mut state.codebase_issues, self.codebase_issues.as_ref());
        set(&mut state.late_symbol_references, self.late_symbol_references.as_ref());
        set(&mut state.reads, self.reads.as_ref());
        set(&mut state.effect_summaries, self.effect_summaries.as_ref());
        set(&mut state.package_errors, self.package_errors.as_ref());
        set(&mut state.reaches_extension, self.reaches_extension.as_ref());
        set(&mut state.named_namespace_classes, self.named_namespace_classes.as_ref());
        set(&mut state.declared_class_likes, self.declared_class_likes.as_ref());
        set(&mut state.named_in_bounds, self.named_in_bounds.as_ref());
    }
}

/// The vendor files the autoloader served an analysis, as a store records them, with the marker of the compile that
/// stored them, as `Record::start` takes it: each file's path, its status taken before its bytes were read, and the
/// hash of those bytes. A restore reads a file again only when its status differs, or isn't older than the marker, as
/// git's index reads a file again only when its stat changed.
#[derive(serde::Serialize, serde::Deserialize)]
struct ServedFiles {
    marker: i64,
    files: Vec<ServedFile>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ServedFile {
    /// The file's name in the project, as [`Autoloader::name_of`] gives it, so a stored analysis restores in a copy of the
    /// project.
    name: PathBuf,
    status: Status,
    source_hash: [u8; 16],
}

/// What [`IncrementalAnalysisService::persist`] encodes into the [`HOSTED`] blob after the state's key and the key of the
/// extension hosts: the project-wide state the analysis with the hosts left, each part of it only where it differs from
/// the analysis without them, its codebase scan and refinements, which only the hosts make, each file only the hosts'
/// analysis holds, as each file a host declares, with its codebase part, and the path of each vendor file the autoloader
/// served it.
#[derive(serde::Serialize, serde::Deserialize)]
struct HostedProject<'state> {
    autoloaded: ServedFiles,
    references: Option<ReferenceGraphs<'state>>,
    pass_reads: Option<Cow<'state, ExtensionReads>>,
    codebase_issues: Option<Cow<'state, IssueCollection>>,
    lifecycle_issues: Option<Cow<'state, IssueCollection>>,
    namespace_classes: Option<Cow<'state, NamespaceClasses>>,
    changing_members: Option<Cow<'state, ChangingMembers>>,
    extern_namespaces: Option<Cow<'state, ExternNamespaces>>,
    declared_returns: Option<Cow<'state, DeclaredReturns>>,
    class_logs: Option<Cow<'state, ClassLogs>>,
    codebase_scan_files: Vec<(FileId, StoredCodebaseScanFile)>,
    refinements: Cow<'state, StableMap<FileId, Vec<DeclarationRefinement>>>,
    files: Vec<(FileId, Shared<FileState>, CodebaseMetadata)>,
}

/// `own`, a part of the analysis with the extension hosts, where it differs from `plain`, that part of the analysis
/// without them, or none.
fn apart<'state, T>(own: &'state T, plain: &T) -> Option<Cow<'state, T>>
where
    T: PartialEq + Clone,
{
    (own != plain).then_some(Cow::Borrowed(own))
}

/// The part of the analysis with the extension hosts that `hosted` holds, or else `plain`, that part of the analysis
/// without them, which [`apart`] left it out for.
fn or_plain<T>(hosted: Option<Cow<'_, T>>, plain: &T) -> T
where
    T: Clone,
{
    hosted.map_or_else(|| plain.clone(), Cow::into_owned)
}

/// The analysis with the extension hosts that [`IncrementalAnalysisService::restore`] read beside the analysis without
/// them, which [`IncrementalAnalysisService::analyze_with_hosts`] lays over it.
struct HostedLayer {
    /// What the hosts gave each file apart from its state without them.
    files: HashMap<FileId, Shared<HostedFile>>,
    /// Each file's codebase part as the hosts' analysis held it, where it held anything else.
    parts: HashMap<FileId, CodebaseMetadata>,
    project: HostedProject<'static>,
}

/// The analysis without the extension hosts, as the service held it when
/// [`IncrementalAnalysisService::analyze_with_hosts`] laid the hosts' analysis over it, which
/// [`IncrementalAnalysisService::persist`] stores beside the hosts' one, whose state it keys by `hosts` too.
struct PlainLayer {
    hosts: Vec<u8>,
    file_states: HashMap<FileId, Shared<FileState>>,
    codebase: CodebaseMetadata,
    prelude_entries: CodebaseEntries,
    native_symbol_references: Shared<SymbolReferences>,
    external_symbol_references: Shared<SymbolReferences>,
    late_symbol_references: Shared<SymbolReferences>,
    pass_reads: ExtensionReads,
    codebase_issues: IssueCollection,
    lifecycle_issues: IssueCollection,
    namespace_classes: NamespaceClasses,
    changing_members: ChangingMembers,
    extern_namespaces: ExternNamespaces,
    declared_returns: DeclaredReturns,
    class_logs: ClassLogs,
    codebase_scan_files: HashMap<FileId, CodebaseScanFile>,
    refinements: StableMap<FileId, Vec<DeclarationRefinement>>,
    autoloaded: Vec<Arc<File>>,
    /// Each file the hosts' layer was laid over, by the state the laying left and what the hosts' layer held, so a file
    /// the hosts' analysis then left alone keeps what its blob holds.
    overlaid: HashMap<FileId, (Shared<FileState>, Shared<HostedFile>)>,
}

/// What [`IncrementalAnalysisService::hosted_parts`] gives: for each file of the analysis without the extension hosts,
/// what the hosts gave it apart from its state there; the parts of the hosts' codebase for the keys of those files as
/// the hosts' analysis holds them, then of each file only it holds; the entries each of them owns in the hosts'
/// codebase, then those none owns; and each file only the hosts' analysis holds, with its state and part.
type HostedParts<'state> = (
    Vec<Option<Shared<HostedFile>>>,
    CodebaseParts<'state>,
    Vec<CodebaseEntries>,
    Vec<(FileId, Shared<FileState>, CodebaseMetadata)>,
);

/// A part [`IncrementalAnalysisService::persist`] stores: its name and its head, the entries it holds and the hosts' copy
/// of them, its file's place among the owners, and the part itself when it is built already.
type Named<'state> = (
    Vec<u8>,
    Option<(FileId, WrittenCallTargets<'state>, Shared<FileState>, Option<Shared<HostedFile>>)>,
    CodebaseEntries,
    Option<CodebaseEntries>,
    usize,
    Option<CodebaseMetadata>,
);

/// What a pass of the service changed, which an analysis with the extension hosts laid over it then rechecks too.
#[derive(Default)]
struct PassChange {
    /// Each file the pass found deleted, with the state it held before, which the analysis with the hosts laid over
    /// the pass's finds deleted too.
    deleted: Vec<(FileId, Shared<FileState>)>,
    /// The symbols whose declarations the pass changed.
    diff: CodebaseDiff,
    /// The namespaces of each module the pass changed.
    modules: WordSet,
}

/// What a pass of the service found to do, which decides what its caller adds before it gives the pass's result.
enum Pass {
    /// It found nothing to analyze, and its result is final.
    Done(AnalysisResult),
    /// It analyzed, and its states wait for their project-wide issues, which the result then collects.
    Analyzed(AnalysisResult),
}

struct SelectiveAnalysisOutput {
    result: AnalysisResult,
    native_symbol_references: SymbolReferences,
    external_symbol_references: SymbolReferences,
    late_symbol_references: SymbolReferences,
    late_symbol_references_by_file: HashMap<FileId, SymbolReferences>,
    reads_by_file: HashMap<FileId, AnalysisReads>,
    /// What the before-analysis hooks and every callback of the hosts' pass read, for every file.
    pass_reads: ExtensionReads,
    /// The entries of the workers' class logs the analysis's responses reported.
    class_logs: ClassLogs,
    per_file_issues: HashMap<FileId, IssueCollection>,
    /// The parse errors of each file the analysis analyzed, which its issues hold too.
    per_file_parse_issues: HashMap<FileId, IssueCollection>,
    /// What each PHP# call runs, of each file of the project the analysis analyzed.
    per_file_call_targets: HashMap<FileId, CallTargets>,
    snapshots: Vec<Arc<FileAnalysisSnapshot>>,
    codebase_issues: IssueCollection,
    per_file_effect_summaries: HashMap<FileId, Vec<EffectSummary>>,
    /// The errors of each package's PHP# file the analysis summarized.
    per_file_package_errors: HashMap<FileId, IssueCollection>,
    /// What the analysis gave the lowering of each PHP# file it analyzed, with whether the file's code reaches a PHP#
    /// extension member, when it kept lowering inputs.
    lowering_inputs: HashMap<FileId, (LoweringInput, bool)>,
}

/// A self-contained incremental analysis service.
///
/// This service manages all the state needed for incremental analysis:
///
/// - The prelude (builtins only), decoded afresh for each analysis from scratch
/// - Current fully-populated codebase
/// - File content hashes and cached per-file scan results
/// - Symbol reference graph
/// - Incremental diff/invalidation state
///
/// It provides two analysis modes:
///
/// - [`analyze()`](Self::analyze): Full analysis from scratch (used for initial run)
/// - [`analyze_incremental()`](Self::analyze_incremental): Incremental analysis that only re-scans changed files and skips analysis of unchanged symbols
pub struct IncrementalAnalysisService {
    database: ReadDatabase,
    codebase: CodebaseMetadata,
    /// The reference graphs, each a copy a store that holds it shares until a pass gives a graph that differs.
    native_symbol_references: Shared<SymbolReferences>,
    external_symbol_references: Shared<SymbolReferences>,
    late_symbol_references: Shared<SymbolReferences>,
    prelude: fn() -> (CodebaseMetadata, SymbolReferences),
    settings: Settings,
    parser_settings: ParserSettings,
    file_states: HashMap<FileId, Shared<FileState>>,
    /// What the before-analysis hooks and every callback of the hosts' pass read in the last analysis, which counts for
    /// every file, since a host can answer a later file from what it read for an earlier one.
    pass_reads: ExtensionReads,
    plugin_registry: Arc<PluginRegistry>,
    initialized: bool,
    codebase_issues: IssueCollection,
    lifecycle_issues: IssueCollection,
    analysis_snapshots: HashMap<FileId, Arc<FileAnalysisSnapshot>>,
    codebase_scan_plan: Option<Arc<CodebaseScanPlan>>,
    codebase_scan_files: HashMap<FileId, CodebaseScanFile>,
    /// Each file's declaration refinements, as the last codebase scan that scanned the file gave them. A file whose
    /// refinements change changes every declaration it holds, though its code stays as it was.
    refinements: StableMap<FileId, Vec<DeclarationRefinement>>,
    /// Whether this process's extension hosts were never given the codebase scan the service holds, as after
    /// [`Self::restore`], so the next analysis gives it to them.
    codebase_scan_unsent: bool,
    /// The class-likes, scans and function-likes of the prelude, each the copy the codebase started from, so
    /// [`Self::persist`] leaves out of the [`SHARED`] part each one no write changed.
    prelude_entries: CodebaseEntries,
    /// Each codebase part of the analysis tree the service last stored or restored, by its name in the tree, so
    /// [`Self::persist`] writes again only the parts that changed since.
    stored: Mutex<HashMap<Vec<u8>, StoredPart>>,
    /// The reference graphs' blob of the analysis tree the service last stored or restored, so [`Self::persist`] writes
    /// it again only when a graph changed since.
    stored_references: Mutex<Option<StoredReferences>>,
    /// The analysis with the extension hosts that [`Self::restore`] read beside the one without them, until
    /// [`Self::analyze_with_hosts`] lays it over that one.
    hosted: Option<HostedLayer>,
    /// The analysis without the extension hosts as it was when [`Self::analyze_with_hosts`] laid the hosts' analysis
    /// over it, which [`Self::persist`] stores beside the hosts' one.
    plain: Option<Box<PlainLayer>>,
    /// What the last pass changed, which [`Self::analyze_with_hosts`] rechecks with the hosts.
    last_change: Option<PassChange>,
    /// Whether [`Self::analyze_with_hosts`] analyzed with the hosts with no analysis without them under it, which
    /// [`Self::persist`] then never stores, since the analysis a compile lowers from never holds what the hosts gave.
    hosted_alone: bool,
    /// The files the last analysis analyzed.
    pub(crate) analyzed_files: HashSet<FileId>,
    /// The class-likes of the codebase that win over a default class-like in their namespace, which every file resolves
    /// its names against.
    namespace_classes: NamespaceClasses,
    /// The members of the codebase that change the value they are called on, which every file's binder counts as writes.
    changing_members: ChangingMembers,
    /// The namespaces the codebase gives libraries whose classes have none, spec section 23, which every PHP# file
    /// resolves its class names against.
    extern_namespaces: ExternNamespaces,
    use_progress_bars: bool,
    scan_only: bool,
    /// Whether each analysis from scratch keeps what it gives the lowering of each PHP# file, which a compile lowers
    /// the file from without analyzing it again.
    keeps_lowering_inputs: bool,
    /// Whether each analysis from scratch keeps the first scan of each file it scans, which the next analysis from
    /// scratch in the run takes instead of scanning the file again.
    keeps_scans: bool,
    /// The first scans the next analysis from scratch takes in place of scanning a file again, and after one that keeps
    /// them, the scans it made.
    scans: Scans,
    node_analysis_files: Option<HashSet<FileId>>,
    /// The Composer packages' `.sharp` files a compile checks as files of the project, whose extension host issues each
    /// analysis leaves out.
    package_files: HashSet<FileId>,
    /// Composer's autoload maps, which serve each analysis from scratch the plain PHP vendor files its files reach.
    autoloader: Option<Arc<Autoloader>>,
    /// The files the autoloader served the last analysis from scratch, which every later database of the service holds.
    autoloaded: Vec<Arc<File>>,
    /// The return each method that takes its return from its body declares, as its file's last scan gave it, which an
    /// analysis replaces with what the body returns.
    declared_returns: DeclaredReturns,
    /// Each extension worker's class log, as the analyses' responses reported it, which each file's reads index.
    class_logs: ClassLogs,
    /// The standard library's codex, which a project's analysis takes the library from, with no file of the library to
    /// scan, analyze or lower.
    library: Option<Arc<LibraryCodex>>,
    /// The effects solve over the analysis the service holds, by the name of that analysis [`Self::effects_name`]
    /// gives, made or read from the store the first time [`Self::effects`] is asked after the name changed, which the
    /// project-wide passes and the compile read.
    effects: OnceLock<(ObjectId, Effects)>,
    /// The store the service last stored its analysis in or restored it from, which holds the effect summaries of
    /// each file, with the effects solve it holds.
    queries: Mutex<Option<StoredQueries>>,
    /// The law reach the last compile walked or read, which [`Self::persist`] stores.
    #[cfg(not(target_arch = "wasm32"))]
    reach: Option<Held<Reach>>,
    /// The files the cascade walk reaches from each file, as the last compile walked or read them, which
    /// [`Self::persist`] stores.
    #[cfg(not(target_arch = "wasm32"))]
    reached_files: Option<Held<compile::ReachedFiles>>,
    /// Each law file of the last law check, by its file, with its refusals and the files its laws reached, which hold
    /// until the file or one of those is analyzed again.
    #[cfg(not(target_arch = "wasm32"))]
    checked_laws: HashMap<FileId, compile::CheckedLaw>,
    /// The findings of the too-wide members and of the unused classes the last project-wide pass made or read, which
    /// [`Self::persist`] stores.
    use_findings: Option<Held<(UseFindings, UseFindings)>>,
    /// The ID of the blob of the standard library's effect summaries, which [`Self::effects_name`] names.
    library_summaries: OnceLock<ObjectId>,
    /// The ID of the blob of the standard library's declarations, which [`Self::declarations_name`] names.
    library_declarations: OnceLock<ObjectId>,
    /// The files a compile analyzed again to lower them, which the tests of what the lowering reads count.
    #[cfg(test)]
    analyzed_to_lower: std::sync::Mutex<HashSet<FileId>>,
    /// The files a compile built the input paths of, which the tests of what an edit compile does count.
    #[cfg(test)]
    inputs_built: std::sync::Mutex<HashSet<FileId>>,
    /// The parts the last [`Self::persist`] encoded again, by their names in the tree, which the store's tests compare
    /// with the files an edit changed.
    #[cfg(test)]
    encoded_parts: Mutex<HashSet<Vec<u8>>>,
    /// How many times the service solved the project's effects, which the tests of what an edit compile does count.
    #[cfg(test)]
    solves: std::sync::atomic::AtomicUsize,
    /// How many files' effect summaries the service read from a store, which the tests of what an edit compile does
    /// count.
    #[cfg(test)]
    summaries_read: std::sync::atomic::AtomicUsize,
    /// How many times a compile walked the reach of the project's laws, which the tests of what an edit compile does
    /// count.
    #[cfg(test)]
    reach_walks: std::sync::atomic::AtomicUsize,
    /// How many times a project-wide pass looked for the too-wide members and the unused classes, which the tests of
    /// what an edit does count.
    #[cfg(test)]
    use_checks: std::sync::atomic::AtomicUsize,
    /// How many times a compile walked the cascade edges of the project, which the tests of what an edit compile does
    /// count.
    #[cfg(test)]
    cascade_walks: std::sync::atomic::AtomicUsize,
    /// How many times the service named the codebase's declarations, which the tests of what an edit does count.
    #[cfg(test)]
    declarations_names: std::sync::atomic::AtomicUsize,
}

#[cfg_attr(test, allow(clippy::missing_fields_in_debug))]
impl std::fmt::Debug for IncrementalAnalysisService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("IncrementalAnalysisService");
        debug
            .field("database", &"<ReadDatabase>")
            .field("codebase", &"<CodebaseMetadata>")
            .field("symbol_references", &"<SymbolReferences>")
            .field("native_symbol_references", &"<SymbolReferences>")
            .field("external_symbol_references", &"<SymbolReferences>")
            .field("late_symbol_references", &"<SymbolReferences>")
            .field("prelude", &"<fn() -> (CodebaseMetadata, SymbolReferences)>")
            .field("settings", &self.settings)
            .field("parser_settings", &self.parser_settings)
            .field("file_states", &format_args!("{} tracked files", self.file_states.len()))
            .field("pass_reads", &self.pass_reads)
            .field("plugin_registry", &"<Arc<PluginRegistry>>")
            .field("initialized", &self.initialized)
            .field("codebase_issues", &self.codebase_issues.len())
            .field("lifecycle_issues", &self.lifecycle_issues.len())
            .field("analysis_snapshots", &self.analysis_snapshots.len())
            .field("codebase_scan_plan", &self.codebase_scan_plan.is_some())
            .field("codebase_scan_files", &self.codebase_scan_files.len())
            .field("refinements", &self.refinements.len())
            .field("codebase_scan_unsent", &self.codebase_scan_unsent)
            .field("prelude_entries", &"<CodebaseEntries>")
            .field("stored", &self.stored.lock().unwrap_or_else(PoisonError::into_inner).len())
            .field(
                "stored_references",
                &self.stored_references.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|stored| stored.id),
            )
            .field("hosted", &self.hosted.as_ref().map(|hosted| hosted.files.len()))
            .field("plain", &self.plain.as_ref().map(|plain| plain.file_states.len()))
            .field("last_change", &self.last_change.as_ref().map(|change| change.deleted.len()))
            .field("hosted_alone", &self.hosted_alone)
            .field("analyzed_files", &self.analyzed_files.len())
            .field("namespace_classes", &self.namespace_classes)
            .field("changing_members", &self.changing_members)
            .field("extern_namespaces", &self.extern_namespaces)
            .field("use_progress_bars", &self.use_progress_bars)
            .field("scan_only", &self.scan_only)
            .field("keeps_lowering_inputs", &self.keeps_lowering_inputs)
            .field("keeps_scans", &self.keeps_scans)
            .field("scans", &self.scans)
            .field("node_analysis_files", &self.node_analysis_files.as_ref().map(HashSet::len))
            .field("package_files", &self.package_files.len())
            .field("autoloader", &self.autoloader.is_some())
            .field("autoloaded", &self.autoloaded.len())
            .field("declared_returns", &self.declared_returns.len())
            .field("class_logs", &self.class_logs)
            .field("library", &self.library.is_some())
            .field("effects", &self.effects.get().map(|(name, _)| name))
            .field(
                "queries",
                &self
                    .queries
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .map(|store| (store.effects, store.reach, store.use_findings, store.reached_files)),
            )
            .field("library_summaries", &self.library_summaries.get())
            .field("library_declarations", &self.library_declarations.get());
        #[cfg(not(target_arch = "wasm32"))]
        debug.field("reach", &self.reach.as_ref().map(|held| held.declarations));
        #[cfg(not(target_arch = "wasm32"))]
        debug.field("reached_files", &self.reached_files.as_ref().map(|held| held.declarations));
        #[cfg(not(target_arch = "wasm32"))]
        debug.field("checked_laws", &self.checked_laws.len());
        debug.field("use_findings", &self.use_findings.as_ref().map(|held| held.declarations));

        debug.finish()
    }
}

impl IncrementalAnalysisService {
    /// The session a run's hooks and listings read the project through, whose texts a plugin parses resolve their names
    /// against the tables this service's files resolve against.
    fn external_session(&self) -> ExternalAnalysisSession {
        ExternalAnalysisSession::from_files(self.database.files()).resolving_names_with(
            self.namespace_classes.clone(),
            self.changing_members.clone(),
            self.extern_namespaces.clone(),
        )
    }

    /// Takes in what a pass read. A pass that ran the hosts on every file replaces the pass's reads with its own, which
    /// brings them back to exact. Any other pass adds its reads to them, since a file it didn't run keeps the reads its
    /// last pass made.
    fn take_pass_reads(&mut self, pass_reads: ExtensionReads, every_file: bool) {
        if every_file {
            self.pass_reads = pass_reads;
        } else {
            self.pass_reads.extend(pass_reads);
        }
    }

    /// Ends a run that exits next: drops the plugin registry, which holds the extension hosts' processes, and the
    /// autoloader, and leaks the rest, which the process's exit frees at once.
    pub fn leak(mut self) {
        drop(self.autoloader.take());
        drop(std::mem::take(&mut self.plugin_registry));
        std::mem::forget(self);
    }

    /// Creates a new incremental analysis service with the given database, prelude, and settings.
    ///
    /// `prelude` returns the codebase and symbol references of the builtins only (no user
    /// symbols). Each analysis from scratch calls it for a fresh base, so the service never
    /// keeps a copy of the prelude besides the codebase it analyzes.
    ///
    /// # Arguments
    ///
    /// * `database` - Read-only file database
    /// * `prelude` - Decodes the prelude's codebase metadata and symbol references
    /// * `settings` - Analyzer settings
    /// * `parser_settings` - Parser settings
    /// * `plugin_registry` - Analyzer plugin registry
    #[must_use]
    pub fn new(
        database: ReadDatabase,
        prelude: fn() -> (CodebaseMetadata, SymbolReferences),
        settings: Settings,
        parser_settings: ParserSettings,
        plugin_registry: Arc<PluginRegistry>,
    ) -> Self {
        Self {
            database,
            codebase: CodebaseMetadata::new(),
            native_symbol_references: Shared::default(),
            external_symbol_references: Shared::default(),
            late_symbol_references: Shared::default(),
            prelude,
            settings,
            parser_settings,
            file_states: HashMap::default(),
            pass_reads: ExtensionReads::default(),
            plugin_registry,
            initialized: false,
            codebase_issues: IssueCollection::default(),
            lifecycle_issues: IssueCollection::default(),
            analysis_snapshots: HashMap::default(),
            codebase_scan_plan: None,
            codebase_scan_files: HashMap::default(),
            refinements: StableMap::default(),
            codebase_scan_unsent: false,
            prelude_entries: CodebaseMetadata::default().shared_entries(),
            stored: Mutex::default(),
            stored_references: Mutex::default(),
            hosted: None,
            plain: None,
            last_change: None,
            hosted_alone: false,
            analyzed_files: HashSet::default(),
            namespace_classes: NamespaceClasses::default(),
            changing_members: ChangingMembers::default(),
            extern_namespaces: ExternNamespaces::default(),
            use_progress_bars: false,
            scan_only: false,
            keeps_lowering_inputs: false,
            keeps_scans: false,
            scans: Scans::default(),
            node_analysis_files: None,
            package_files: HashSet::default(),
            autoloader: None,
            autoloaded: Vec::new(),
            declared_returns: StableMap::default(),
            class_logs: ClassLogs::default(),
            library: None,
            effects: OnceLock::new(),
            queries: Mutex::default(),
            #[cfg(not(target_arch = "wasm32"))]
            reach: None,
            #[cfg(not(target_arch = "wasm32"))]
            reached_files: None,
            #[cfg(not(target_arch = "wasm32"))]
            checked_laws: HashMap::default(),
            use_findings: None,
            library_summaries: OnceLock::new(),
            library_declarations: OnceLock::new(),
            #[cfg(test)]
            analyzed_to_lower: std::sync::Mutex::default(),
            #[cfg(test)]
            inputs_built: std::sync::Mutex::default(),
            #[cfg(test)]
            encoded_parts: Mutex::default(),
            #[cfg(test)]
            solves: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            summaries_read: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            reach_walks: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            use_checks: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            cascade_walks: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            declarations_names: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Serves each analysis from scratch, through `autoloader`, the plain PHP vendor file of each class-like its files
    /// reach, which the database doesn't hold.
    #[must_use]
    pub fn with_autoloader(mut self, autoloader: Option<Arc<Autoloader>>) -> Self {
        self.autoloader = autoloader;
        self
    }

    /// The files the autoloader served the last analysis from scratch, which the service's database holds beside the
    /// database it was given.
    #[must_use]
    pub fn autoloaded(&self) -> &[Arc<File>] {
        &self.autoloaded
    }

    /// Keeps, from each analysis from scratch, what it gives the lowering of each PHP# file, so a compile lowers each
    /// file from the analysis it already made. A compile after an incremental analysis analyzes each file it lowers
    /// again.
    #[must_use]
    pub fn keeping_lowering_inputs(mut self) -> Self {
        self.keeps_lowering_inputs = true;
        self
    }

    /// Keeps, from each analysis from scratch, the first scan of each file it scans, which [`Self::take_scans`] hands
    /// to the next analysis of the same files in the run.
    #[must_use]
    pub fn keeping_scans(mut self) -> Self {
        self.keeps_scans = true;
        self
    }

    /// The scans the last analysis from scratch kept, which the service no longer holds.
    pub fn take_scans(&mut self) -> Scans {
        std::mem::take(&mut self.scans)
    }

    /// Gives the next analysis from scratch `scans`, another analysis's, which it takes for each file it holds unchanged
    /// and scans with the same settings, instead of scanning the file again.
    #[must_use]
    pub fn with_scans(mut self, scans: Scans) -> Self {
        self.scans = scans;
        self
    }

    /// Leaves the extension host issues of `package_files` out of each analysis: the Composer packages' `.sharp` files a
    /// compile checks as files of the project, which only the checker's own errors refuse.
    #[must_use]
    pub fn with_package_files(mut self, package_files: impl IntoIterator<Item = FileId>) -> Self {
        self.package_files = package_files.into_iter().collect();
        self
    }

    /// Takes the standard library from `library`, its codex, in place of its files, which the database then holds only
    /// as built-in files that no analysis scans. With none, a project's analysis has no library but the files it holds.
    #[must_use]
    pub fn with_library(mut self, library: Option<Arc<LibraryCodex>>) -> Self {
        self.library = library;
        self.effects.take();
        self.library_summaries.take();
        self.library_declarations.take();
        self
    }

    /// Draws a progress bar for each file pass when `use_progress_bars` is set.
    #[must_use]
    pub fn with_progress_bars(mut self, use_progress_bars: bool) -> Self {
        self.use_progress_bars = use_progress_bars;
        self
    }

    /// Builds the codebase and runs the before-analysis hooks, then analyzes no file.
    ///
    /// Each analysis then reports only the issues those hooks raise and each host file's parse errors.
    #[must_use]
    pub fn scan_only(mut self) -> Self {
        self.scan_only = true;
        self
    }

    /// Discards every result of past analyses, so the next analysis must be [`analyze()`](Self::analyze).
    ///
    /// Call this after an analysis fails: a failed analysis leaves its state half updated.
    pub fn reset(&mut self) {
        self.codebase = CodebaseMetadata::new();
        self.native_symbol_references = Shared::default();
        self.external_symbol_references = Shared::default();
        self.late_symbol_references = Shared::default();
        self.file_states.clear();
        self.initialized = false;
        self.codebase_issues = IssueCollection::default();
        self.lifecycle_issues = IssueCollection::default();
        self.analysis_snapshots.clear();
        self.codebase_scan_plan = None;
        self.codebase_scan_unsent = false;
        self.stored.get_mut().unwrap_or_else(PoisonError::into_inner).clear();
        self.hosted = None;
        self.plain = None;
        self.last_change = None;
        self.hosted_alone = false;
        self.codebase_scan_files.clear();
        self.refinements.clear();
        self.namespace_classes = NamespaceClasses::default();
        self.changing_members = ChangingMembers::default();
        self.extern_namespaces = ExternNamespaces::default();
        self.autoloaded.clear();
        self.declared_returns.clear();
        self.effects.take();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reach = None;
            self.reached_files = None;
            self.checked_laws.clear();
        }
        self.use_findings = None;
    }

    /// The record of `files`, which the autoloader served an analysis, for a store under `marker`, or `None` when a file
    /// has no path, or no status the autoloader took before it read the file, to read it again by.
    fn served_files(&self, files: &[Arc<File>], marker: i64) -> Option<ServedFiles> {
        let autoloader = self.autoloader.as_deref();
        let files = files
            .iter()
            .map(|file| {
                let autoloader = autoloader?;
                let path = file.path.as_deref()?;
                let status = autoloader.status(path)?;

                Some(ServedFile { name: autoloader.name_of(path), status, source_hash: file.source_hash() })
            })
            .collect::<Option<Vec<_>>>()?;

        Some(ServedFiles { marker, files })
    }

    /// Stores the service's state after its last analysis in `objects`, as a tree [`Self::restore`] reads back, and
    /// gives the tree's ID: each file's state with the codebase part it owns, and the part of the class-likes and
    /// function-likes no file owns, each in a blob of its own, and the rest of the state in the [`STATE`] blob after
    /// `key`, the reference graphs among it, so a later run rechecks only what changed since, as watch mode does, the
    /// extensions' codebase scan and its refinements included. A part whose file's state and entries no write replaced
    /// since the service last stored or restored it keeps its blob, unencoded and unwritten. After
    /// [`Self::analyze_with_hosts`] the tree holds the analysis without the hosts as that call kept it, and beside each
    /// file's state and part, what the hosts' analysis holds apart from them, with the rest of the hosts' state in the
    /// [`HOSTED`] blob after the hosts' key. Every object it adds goes into one pack, which it writes before it gives the
    /// tree. Each vendor file the autoloader served is recorded with the status the autoloader took before it read the
    /// file, the hash of what it read, and `marker`, the start of the compile that stores it, as `Record::start` takes
    /// it. None before the first analysis, and when a vendor file the autoloader served has no path or no status to
    /// read it again by.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when the state does not encode, or an object can't be written.
    pub fn persist(&self, key: &[u8], marker: i64, objects: &Objects) -> Result<Option<ObjectId>, OrchestratorError> {
        if !self.initialized || self.hosted_alone {
            return Ok(None);
        }
        let plain = self.plain.as_deref();
        let autoloaded = plain.map_or(&self.autoloaded, |plain| &plain.autoloaded);
        let Some(autoloaded) = self.served_files(autoloaded, marker) else {
            return Ok(None);
        };
        let mut owners: Vec<(&FileId, &Shared<FileState>)> =
            plain.map_or(&self.file_states, |plain| &plain.file_states).iter().collect();
        owners.sort_unstable_by_key(|(file_id, _)| **file_id);
        let codebase = plain.map_or(&self.codebase, |plain| &plain.codebase);
        let keys: Vec<&CodebaseEntryKeys> = owners.iter().map(|(_, state)| &state.entry_keys).collect();
        let parts = codebase.parts(&keys);
        let mut rest = parts.part(keys.len());
        let mut shared = rest.split_off_shared_entries();
        shared.remove_entries_shared_with(plain.map_or(&self.prelude_entries, |plain| &plain.prelude_entries));
        let mut entries = codebase.file_entries(&keys);
        entries.truncate(keys.len());
        let left = vec![shared.shared_entries()];
        let (hosted_files, hosted_parts, hosted_entries, only): (_, _, Vec<Option<CodebaseEntries>>, _) = match plain {
            Some(plain) => {
                let (files, parts, entries, only) = self.hosted_parts(plain, &owners);

                (files, Some(parts), entries.into_iter().take(owners.len()).map(Some).collect(), only)
            }
            None => (owners.iter().map(|_| None).collect(), None, owners.iter().map(|_| None).collect(), Vec::new()),
        };
        let summaries: Vec<EffectSummaries> = owners
            .iter()
            .map(|(_, state)| state.effect_summaries.clone())
            .chain(hosted_files.iter().flatten().filter_map(|file| file.effect_summaries.clone()))
            .chain(only.iter().map(|(_, state, _)| state.effect_summaries.clone()))
            .collect();
        // Each part by its name and its head, with the entries it holds and the hosts' copy of them, its file's place
        // among the owners, and the part itself for the [`SHARED`] part, which the rest gave already.
        let named: Vec<Named> = owners
            .iter()
            .zip(hosted_files)
            .zip(entries)
            .zip(hosted_entries)
            .enumerate()
            .map(|(index, ((((file_id, state), file), entries), hosted_entries))| {
                let written = WrittenCallTargets { state, codebase };
                let head = Some((**file_id, written, Shared::clone(state), file));

                (part_name(**file_id), head, entries, hosted_entries, index, None)
            })
            .chain(
                left.into_iter()
                    .zip(std::iter::once(shared))
                    .map(|(entries, shared)| (SHARED.to_vec(), None, entries, None, keys.len(), Some(shared))),
            )
            .collect();
        let mut last = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = &*last;
        let batch = objects.batch().map_err(not_stored)?;
        let stored: Vec<(Vec<u8>, StoredPart, bool)> = named
            .into_par_iter()
            .map(|(name, head, entries, hosted_entries, index, built)| {
                // The hosts' copy of a part that holds the same copies of its entries is the part itself, and so is one
                // that encodes to the same bytes.
                let hosted_entries =
                    hosted_entries.filter(|hosted_entries| !hosted_entries.shares_entries_with(&entries));
                let state = head.as_ref().map(|(_, _, state, _)| state);
                let file = head.as_ref().and_then(|(_, _, _, file)| file.as_ref());
                let (id, hosted_entries, encoded) = match previous.get(&name) {
                    Some(last) if last.holds(state, &entries, file, hosted_entries.as_ref()) => {
                        (last.id, hosted_entries, false)
                    }
                    _ => {
                        let part = built.unwrap_or_else(|| parts.part(index));
                        let hosted_part = match (&hosted_parts, &hosted_entries) {
                            (Some(hosted_parts), Some(_)) => {
                                let hosted_part = hosted_parts.part(index);

                                (encode(&hosted_part)? != encode(&part)?).then_some(hosted_part)
                            }
                            _ => None,
                        };
                        let blob = encode_part(&(&head, &part, &hosted_part))?;

                        (batch.write_blob(&blob).map_err(not_stored)?, hosted_part.and(hosted_entries), true)
                    }
                };
                let (state, hosted) = match head {
                    Some((_, _, state, hosted)) => (Some(state), hosted),
                    None => (None, None),
                };

                Ok((name, StoredPart { id, state, entries, hosted, hosted_entries }, encoded))
            })
            .collect::<Result<_, OrchestratorError>>()?;
        let mut queries = self.queries.lock().unwrap_or_else(PoisonError::into_inner);
        let same_store = queries.as_ref().filter(|store| store.objects.folder() == objects.folder());
        let (summaries_tree, summaries_held) = store_summaries(
            summaries,
            &batch,
            same_store.map(|store| &store.summaries),
            queries.as_ref().map(|store| &store.objects),
        )?;
        let declarations = self.declarations_name();
        let effects = match self.effects.get() {
            Some((name, effects)) => Some((
                *name,
                match same_store.and_then(|store| store.effects) {
                    Some((stored, blob)) if stored == *name => blob,
                    _ => effects.write(&batch)?,
                },
            )),
            None => same_store
                .and_then(|store| store.effects)
                .filter(|(stored, _)| *stored == self.effects_name(declarations)),
        };
        let own = [&self.native_symbol_references, &self.external_symbol_references, &self.late_symbol_references];
        let references = plain.map_or(own, |plain| {
            [&plain.native_symbol_references, &plain.external_symbol_references, &plain.late_symbol_references]
        });
        let mut stored_references = self.stored_references.lock().unwrap_or_else(PoisonError::into_inner);
        let references_held = stored_references.as_ref().is_some_and(|last| last.holds(references));
        let references_id = match &*stored_references {
            Some(last) if references_held => last.id,
            _ => batch.write_blob(&encode_part(&ReferenceGraphs::of(references))?).map_err(not_stored)?,
        };
        let stored_answer = |answer: fn(&StoredQueries) -> Option<(ObjectId, ObjectId)>| same_store.and_then(answer);
        #[cfg(not(target_arch = "wasm32"))]
        let reach = self.stored_answer(
            declarations,
            self.reach.as_ref(),
            &[],
            references,
            references_id,
            stored_answer(|store| store.reach),
            &batch,
        )?;
        #[cfg(not(target_arch = "wasm32"))]
        let reached_files = self.stored_answer(
            declarations,
            self.reached_files.as_ref(),
            &self.plugin_reads_name(),
            references,
            references_id,
            stored_answer(|store| store.reached_files),
            &batch,
        )?;
        #[cfg(target_arch = "wasm32")]
        let (reach, reached_files): (Option<(ObjectId, ObjectId)>, Option<(ObjectId, ObjectId)>) = (None, None);
        let use_findings = self.stored_answer(
            declarations,
            self.use_findings.as_ref(),
            &file_ids(&self.test_files()),
            references,
            references_id,
            stored_answer(|store| store.use_findings),
            &batch,
        )?;

        let pass_reads = plain.map_or(&self.pass_reads, |plain| &plain.pass_reads);
        let codebase_issues = plain.map_or(&self.codebase_issues, |plain| &plain.codebase_issues);
        let lifecycle_issues = plain.map_or(&self.lifecycle_issues, |plain| &plain.lifecycle_issues);
        let namespace_classes = plain.map_or(&self.namespace_classes, |plain| &plain.namespace_classes);
        let changing_members = plain.map_or(&self.changing_members, |plain| &plain.changing_members);
        let extern_namespaces = plain.map_or(&self.extern_namespaces, |plain| &plain.extern_namespaces);
        let declared_returns = plain.map_or(&self.declared_returns, |plain| &plain.declared_returns);
        let class_logs = plain.map_or(&self.class_logs, |plain| &plain.class_logs);
        let codebase_scan_files = plain.map_or(&self.codebase_scan_files, |plain| &plain.codebase_scan_files);
        let refinements = plain.map_or(&self.refinements, |plain| &plain.refinements);
        let state = Persisted {
            codebase: Cow::Owned(rest),
            pass_reads: Cow::Borrowed(pass_reads),
            codebase_issues: Cow::Borrowed(codebase_issues),
            lifecycle_issues: Cow::Borrowed(lifecycle_issues),
            namespace_classes: Cow::Borrowed(namespace_classes),
            changing_members: Cow::Borrowed(changing_members),
            extern_namespaces: Cow::Borrowed(extern_namespaces),
            declared_returns: Cow::Borrowed(declared_returns),
            class_logs: Cow::Borrowed(class_logs),
            codebase_scan_files: codebase_scan_files.iter().map(|(file_id, scan)| (*file_id, scan.stored())).collect(),
            refinements: Cow::Borrowed(refinements),
            autoloaded,
            effects: effects.map(|(name, _)| *name.as_bytes()),
            reach: reach.map(|(name, _)| *name.as_bytes()),
            use_findings: use_findings.map(|(name, _)| *name.as_bytes()),
            reached_files: reached_files.map(|(name, _)| *name.as_bytes()),
        };
        let mut bytes = key.to_vec();
        bytes.extend(encode_part(&state)?);
        let mut tree = Tree::new();
        let mut hosted_bytes = 0;
        if let Some(plain) = plain {
            let Some(hosted_autoloaded) = self.served_files(&self.autoloaded, marker) else {
                return Ok(None);
            };
            let project = HostedProject {
                autoloaded: hosted_autoloaded,
                references: own
                    .into_iter()
                    .zip(references)
                    .any(|(own, plain)| !Shared::ptr_eq(own, plain) && **own != **plain)
                    .then(|| ReferenceGraphs::of(own)),
                pass_reads: apart(&self.pass_reads, pass_reads),
                codebase_issues: apart(&self.codebase_issues, codebase_issues),
                lifecycle_issues: apart(&self.lifecycle_issues, lifecycle_issues),
                namespace_classes: apart(&self.namespace_classes, namespace_classes),
                changing_members: apart(&self.changing_members, changing_members),
                extern_namespaces: apart(&self.extern_namespaces, extern_namespaces),
                declared_returns: apart(&self.declared_returns, declared_returns),
                class_logs: apart(&self.class_logs, class_logs),
                codebase_scan_files: self
                    .codebase_scan_files
                    .iter()
                    .map(|(file_id, scan)| (*file_id, scan.stored()))
                    .collect(),
                refinements: Cow::Borrowed(&self.refinements),
                files: only,
            };
            let mut hosted = key.to_vec();
            hosted.extend(&plain.hosts);
            hosted.extend(encode_part(&project)?);
            hosted_bytes = hosted.len();
            tree.insert(HOSTED, Kind::Blob, batch.write_blob(&hosted).map_err(not_stored)?);
        }
        tracing::debug!(
            "Stored the analysis, encoding {} of its {} codebase parts again, its state of {} bytes and the extension \
             hosts' state of {hosted_bytes} bytes.",
            stored.iter().filter(|(.., encoded)| *encoded).count(),
            stored.len(),
            bytes.len()
        );
        tree.insert(STATE, Kind::Blob, batch.write_blob(&bytes).map_err(not_stored)?);
        tree.insert(REFERENCES, Kind::Blob, references_id);
        tree.insert(EFFECT_SUMMARIES, Kind::Tree, summaries_tree);
        if let Some((_, blob)) = effects {
            tree.insert(EFFECTS, Kind::Blob, blob);
        }
        if let Some((_, blob)) = reach {
            tree.insert(REACH, Kind::Blob, blob);
        }
        if let Some((_, blob)) = use_findings {
            tree.insert(USE_FINDINGS, Kind::Blob, blob);
        }
        if let Some((_, reached)) = reached_files {
            tree.insert(REACHED_FILES, Kind::Tree, reached);
        }
        for (name, part, _) in &stored {
            tree.insert(name.clone(), Kind::Blob, part.id);
        }
        let root = batch.write_tree(&tree).map_err(not_stored)?;
        batch.finish().map_err(not_stored)?;
        #[cfg(test)]
        {
            *self.encoded_parts.lock().unwrap_or_else(PoisonError::into_inner) = stored
                .iter()
                .filter(|(.., encoded)| *encoded)
                .map(|(name, ..)| name.clone())
                .chain([STATE.to_vec()])
                .chain((!references_held).then(|| REFERENCES.to_vec()))
                .chain((hosted_bytes > 0).then(|| HOSTED.to_vec()))
                .collect();
        }
        *last = stored.into_iter().map(|(name, part, _)| (name, part)).collect();
        *stored_references = Some(StoredReferences { id: references_id, graphs: references.map(Shared::clone) });
        *queries = Some(StoredQueries {
            objects: Objects::at(objects.folder()),
            effects,
            reach,
            use_findings,
            reached_files,
            summaries: (summaries_tree, summaries_held),
        });

        Ok(Some(root))
    }

    /// For each of `owners`, the files of `plain`, the analysis without the extension hosts, with their states there:
    /// what the hosts' analysis the service holds now gave the file apart from that state; the keys of those files as
    /// the hosts' analysis holds them, then of each file only it holds, and the entries each owns in the hosts' codebase,
    /// in that order; and each file only the hosts' analysis holds, with its state and part.
    fn hosted_parts<'state>(
        &'state self,
        plain: &PlainLayer,
        owners: &[(&FileId, &'state Shared<FileState>)],
    ) -> HostedParts<'state> {
        let mut only: Vec<(&FileId, &Shared<FileState>)> =
            self.file_states.iter().filter(|(file_id, _)| !plain.file_states.contains_key(file_id)).collect();
        only.sort_unstable_by_key(|(file_id, _)| **file_id);
        let keys: Vec<&CodebaseEntryKeys> = owners
            .iter()
            .map(|(file_id, state)| {
                self.file_states.get(file_id).map_or(&state.entry_keys, |hosted| &hosted.entry_keys)
            })
            .chain(only.iter().map(|(_, state)| &state.entry_keys))
            .collect();
        let entries = self.codebase.file_entries(&keys);
        let parts = self.codebase.parts(&keys);
        let files = owners
            .iter()
            .map(|(file_id, plain_state)| match self.file_states.get(file_id) {
                Some(state) if !Shared::ptr_eq(state, plain_state) => match plain.overlaid.get(file_id) {
                    Some((overlay, file)) if Shared::ptr_eq(overlay, state) => Some(Shared::clone(file)),
                    _ => HostedFile::between(plain_state, state).map(Shared::new),
                },
                _ => None,
            })
            .collect();
        let only = only
            .into_iter()
            .enumerate()
            .map(|(place, (file_id, state))| (*file_id, Shared::clone(state), parts.part(owners.len() + place)))
            .collect();

        (files, parts, entries, only)
    }

    /// Takes the state [`Self::persist`] stored in `objects` as the tree `root` as the state its last analysis left:
    /// the analysis's state, its codebase joined again from its parts, with the database the service was made with and
    /// each vendor file the autoloader served then, read again, so [`Self::analyze_incremental`] rechecks each file that
    /// changed since, and gives this process's extension hosts the codebase scan the state holds. Returns whether it took
    /// it. It takes none, and the service stays as it was, when the tree or one of its blobs is missing or holds no
    /// state, when its state wasn't stored under `key`, and when a vendor file served then is gone. With `hosts`, the key
    /// of the extension hosts, it also takes the analysis with those hosts the tree holds beside that one, when it was
    /// stored under `key` and `hosts`, for [`Self::analyze_with_hosts`] to lay over it. Each vendor file is classified
    /// with `folders`, the run's real paths.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when a vendor file served then can't be read, or the extensions' codebase scan
    /// plan can't be made.
    pub fn restore(
        &mut self,
        objects: &Objects,
        root: ObjectId,
        key: &[u8],
        hosts: Option<&[u8]>,
        folders: &CanonicalFolders,
    ) -> Result<bool, OrchestratorError> {
        let Ok(tree) = objects.read_tree(root) else {
            return Ok(false);
        };
        let Some(bytes) = tree.get(STATE).and_then(|(_, id)| objects.read_blob(id).ok()) else {
            return Ok(false);
        };
        let Some(Ok(state)) = bytes.strip_prefix(key).map(decode_part::<Persisted<'static>>) else {
            return Ok(false);
        };
        let references = if self.scan_only {
            None
        } else {
            let Some((id, Ok(references))) = tree
                .get(REFERENCES)
                .and_then(|(_, id)| Some((id, objects.read_blob(id).ok()?)))
                .map(|(id, bytes)| (id, decode_part::<ReferenceGraphs<'static>>(&bytes)))
            else {
                return Ok(false);
            };
            Some((id, references))
        };
        let project = hosts.and_then(|hosts| {
            let bytes = objects.read_blob(tree.get(HOSTED)?.1).ok()?;
            let encoded = bytes.strip_prefix(key)?.strip_prefix(hosts)?;

            decode_part::<HostedProject<'static>>(encoded).ok()
        });
        let Some(summaries) = tree.get(EFFECT_SUMMARIES).and_then(|(_, id)| {
            let named = objects.read_tree(id).ok()?;

            Some((id, named.iter().map(|(_, _, blob)| blob).collect::<HashSet<ObjectId>>()))
        }) else {
            return Ok(false);
        };
        let effects = state.effects.zip(tree.get(EFFECTS)).map(|(name, (_, blob))| (ObjectId::from_bytes(name), blob));
        let reach = state.reach.zip(tree.get(REACH)).map(|(name, (_, blob))| (ObjectId::from_bytes(name), blob));
        let use_findings =
            state.use_findings.zip(tree.get(USE_FINDINGS)).map(|(name, (_, blob))| (ObjectId::from_bytes(name), blob));
        let reached_files = state
            .reached_files
            .zip(tree.get(REACHED_FILES))
            .map(|(name, (_, reached))| (ObjectId::from_bytes(name), reached));
        let named: Vec<(Vec<u8>, ObjectId)> = tree
            .iter()
            .filter(|(name, ..)| {
                ![STATE, REFERENCES, HOSTED, EFFECT_SUMMARIES, EFFECTS, REACH, USE_FINDINGS, REACHED_FILES]
                    .contains(name)
            })
            .map(|(name, _, id)| (name.to_vec(), id))
            .collect();
        let Some(parts) = named
            .into_par_iter()
            .map(|(name, id)| {
                let bytes = objects.read_blob(id).ok()?;
                let blob = decode_part::<PartBlob>(&bytes).ok()?;

                Some((name, id, blob))
            })
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(false);
        };
        let mut autoloaded = Vec::with_capacity(state.autoloaded.files.len());
        for served in &state.autoloaded.files {
            let recorded = Some((served.status, served.source_hash, state.autoloaded.marker));
            let Some(file) = self
                .autoloader
                .as_ref()
                .map(|autoloader| {
                    autoloader.read(
                        &autoloader.path_of(&served.name),
                        folders,
                        |id| self.database.get(&id).ok(),
                        recorded,
                    )
                })
                .transpose()?
                .flatten()
            else {
                return Ok(false);
            };
            autoloaded.push(file);
        }
        self.database.extend(autoloaded.iter().cloned());
        self.autoloaded = autoloaded;
        let mut file_states = HashMap::default();
        let mut stored = HashMap::default();
        let mut joined = Vec::with_capacity(parts.len());
        let mut hosted_files = HashMap::default();
        let mut hosted_parts = HashMap::default();
        for (name, id, (file, part, hosted_part)) in parts {
            let hosted_entries = hosted_part.as_ref().map(CodebaseMetadata::shared_entries);
            let (state, hosted) = match file {
                Some((file_id, call_targets, mut state, hosted)) => {
                    state.call_targets = call_targets;
                    file_states.insert(file_id, Shared::clone(&state));
                    if let Some(hosted) = &hosted {
                        hosted_files.insert(file_id, Shared::clone(hosted));
                    }
                    if let Some(hosted_part) = hosted_part {
                        hosted_parts.insert(file_id, hosted_part);
                    }
                    (Some(state), hosted)
                }
                None => (None, None),
            };
            stored.insert(name, StoredPart { id, state, entries: part.shared_entries(), hosted, hosted_entries });
            joined.push(part);
        }
        self.hosted = project.map(|project| HostedLayer { files: hosted_files, parts: hosted_parts, project });
        self.plain = None;
        self.last_change = None;
        self.hosted_alone = false;
        self.file_states = file_states;
        let Ok(prelude) = decode_part::<CodebaseMetadata>(mago_prelude::ENCODED_ENTRIES) else {
            return Ok(false);
        };
        self.prelude_entries = prelude.shared_entries();
        let mut codebase = state.codebase.into_owned();
        codebase.join(std::iter::once(prelude).chain(joined));
        self.codebase = codebase;
        self.effects.take();
        *self.queries.get_mut().unwrap_or_else(PoisonError::into_inner) = Some(StoredQueries {
            objects: Objects::at(objects.folder()),
            effects,
            reach,
            use_findings,
            reached_files,
            summaries,
        });
        self.use_findings = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reach = None;
            self.reached_files = None;
            self.checked_laws.clear();
        }
        *self.stored.get_mut().unwrap_or_else(PoisonError::into_inner) = stored;
        if let Some((id, references)) = references {
            self.native_symbol_references = Shared::new(references.native.into_owned());
            self.external_symbol_references = Shared::new(references.external.into_owned());
            self.late_symbol_references = Shared::new(references.late.into_owned());
            *self.stored_references.get_mut().unwrap_or_else(PoisonError::into_inner) = Some(StoredReferences {
                id,
                graphs: [
                    Shared::clone(&self.native_symbol_references),
                    Shared::clone(&self.external_symbol_references),
                    Shared::clone(&self.late_symbol_references),
                ],
            });
        }
        self.pass_reads = state.pass_reads.into_owned();
        self.codebase_issues = state.codebase_issues.into_owned();
        self.lifecycle_issues = state.lifecycle_issues.into_owned();
        self.namespace_classes = state.namespace_classes.into_owned();
        self.changing_members = state.changing_members.into_owned();
        self.extern_namespaces = state.extern_namespaces.into_owned();
        self.declared_returns = state.declared_returns.into_owned();
        self.class_logs = state.class_logs.into_owned();
        self.codebase_scan_files = state
            .codebase_scan_files
            .into_iter()
            .filter_map(|(file_id, scan)| {
                let file = self.database.get(&file_id).ok()?;

                Some((file_id, CodebaseScanFile::restored(file, scan)))
            })
            .collect();
        self.refinements = state.refinements.into_owned();
        self.codebase_scan_plan = self
            .plugin_registry
            .external_codebase_scan_plan()
            .map_err(mago_analyzer::error::AnalysisError::from)?
            .map(Arc::new);
        self.codebase_scan_unsent = true;
        self.initialized = true;
        tracing::debug!(
            "Restored the analysis of {} files, {} the analysis with the extension hosts.",
            self.file_states.len(),
            if self.hosted.is_some() { "with" } else { "without" }
        );

        Ok(true)
    }

    /// Analyzes with the extension hosts of `plugin_registry` as their own analysis, over the analysis without them the
    /// service holds, and keeps that one as it was for [`Self::persist`] to store beside the hosts' one, whose state it
    /// keys by `hosts`, the key of those hosts. The hosts' analysis [`Self::restore`] read under that key is laid over
    /// it, and the recheck takes what the last pass changed as changed since: each file that pass analyzed is analyzed
    /// again with the hosts, and the declarations, modules and reads that pass's and this one's changes reach decide
    /// the rest, as they decide an incremental analysis. With no such analysis, as after a change to a host, or when a
    /// vendor file the autoloader served it is gone, every file is analyzed with the hosts from scratch, from the scans
    /// the last pass kept. The service then holds the analysis with the hosts, whose files take the project-wide passes'
    /// issues from the analysis without them, which ran those passes, so the hosts' analysis runs none. One with no
    /// analysis without the hosts under it analyzes with the hosts alone, the passes included, and [`Self::persist`]
    /// stores none of it. The recheck classifies each vendor file with `folders`, the run's real paths.
    ///
    /// # Errors
    ///
    /// Returns an error when the external analyzer failed to start, a vendor file served then can't be read, or the
    /// analysis fails.
    pub fn analyze_with_hosts(
        &mut self,
        plugin_registry: Arc<PluginRegistry>,
        hosts: Vec<u8>,
        folders: &CanonicalFolders,
    ) -> Result<AnalysisResult, OrchestratorError> {
        self.plugin_registry = plugin_registry;
        self.keeps_lowering_inputs = false;
        if !self.initialized {
            self.hosted_alone = true;

            return self.analyze();
        }
        let mut hosted = self.hosted.take();
        let mut served = Vec::new();
        let mut gone = false;
        for (entry, marker) in hosted.iter().flat_map(|hosted| {
            let autoloaded = &hosted.project.autoloaded;
            autoloaded.files.iter().map(|entry| (entry, autoloaded.marker))
        }) {
            let recorded = Some((entry.status, entry.source_hash, marker));
            match self
                .autoloader
                .as_ref()
                .map(|autoloader| {
                    autoloader.read(
                        &autoloader.path_of(&entry.name),
                        folders,
                        |id| self.database.get(&id).ok(),
                        recorded,
                    )
                })
                .transpose()?
                .flatten()
            {
                Some(file) => served.push(file),
                None => gone = true,
            }
        }
        if gone {
            hosted = None;
        }
        let mut plain = PlainLayer {
            hosts,
            file_states: self.file_states.clone(),
            codebase: self.codebase.clone(),
            prelude_entries: std::mem::replace(&mut self.prelude_entries, CodebaseMetadata::default().shared_entries()),
            native_symbol_references: std::mem::take(&mut self.native_symbol_references),
            external_symbol_references: std::mem::take(&mut self.external_symbol_references),
            late_symbol_references: std::mem::take(&mut self.late_symbol_references),
            pass_reads: std::mem::take(&mut self.pass_reads),
            codebase_issues: std::mem::take(&mut self.codebase_issues),
            lifecycle_issues: std::mem::take(&mut self.lifecycle_issues),
            namespace_classes: self.namespace_classes.clone(),
            changing_members: self.changing_members.clone(),
            extern_namespaces: self.extern_namespaces.clone(),
            declared_returns: std::mem::take(&mut self.declared_returns),
            class_logs: std::mem::take(&mut self.class_logs),
            codebase_scan_files: std::mem::take(&mut self.codebase_scan_files),
            refinements: std::mem::take(&mut self.refinements),
            autoloaded: self.autoloaded.clone(),
            overlaid: HashMap::default(),
        };
        let change = self.last_change.take();
        let pass = match hosted {
            Some(hosted) => {
                let change = change.unwrap_or_default();
                let again = std::mem::take(&mut self.analyzed_files);
                self.lay_over(hosted, &mut plain, &change, &again);
                self.database.extend(served.iter().cloned());
                self.autoloaded = served;
                self.codebase_scan_plan = self
                    .plugin_registry
                    .external_codebase_scan_plan()
                    .map_err(mago_analyzer::error::AnalysisError::from)?
                    .map(Arc::new);
                self.codebase_scan_unsent = true;

                self.recheck(None, &again, Some(change), folders)
            }
            None => self.analyze_files(),
        };
        let result = pass.map(|pass| {
            self.take_project_issues(&plain);

            self.finished(pass)
        });
        self.plain = Some(Box::new(plain));

        result
    }

    /// Lays `hosted`, the analysis with the extension hosts [`Self::restore`] read, over the analysis without them the
    /// service holds, which `plain` keeps as it was, but on each file of `analyzed`, which the last pass analyzed and the
    /// hosts' analysis then analyzes again. Each file `change`, that pass's, found deleted gets back the state it held
    /// before, as the hosts' analysis left it, so that analysis finds it deleted too.
    fn lay_over(
        &mut self,
        hosted: HostedLayer,
        plain: &mut PlainLayer,
        change: &PassChange,
        analyzed: &HashSet<FileId>,
    ) {
        let HostedLayer { files, parts, project } = hosted;
        for (file_id, state) in &change.deleted {
            self.file_states.insert(*file_id, Shared::clone(state));
        }
        for (file_id, file) in files {
            if !analyzed.contains(&file_id)
                && let Some(state) = self.file_states.get_mut(&file_id)
            {
                file.lay_over(state);
                plain.overlaid.insert(file_id, (Shared::clone(state), file));
            }
        }
        let mut joined = Vec::new();
        for (file_id, part) in parts {
            if !analyzed.contains(&file_id)
                && let Some(state) = plain.file_states.get(&file_id)
            {
                self.codebase.remove_entries_by_keys(&state.entry_keys);
                joined.push(part);
            }
        }
        let HostedProject {
            autoloaded: _,
            references,
            pass_reads,
            codebase_issues,
            lifecycle_issues,
            namespace_classes,
            changing_members,
            extern_namespaces,
            declared_returns,
            class_logs,
            codebase_scan_files,
            refinements,
            files: only_hosted,
        } = project;
        for (file_id, state, part) in only_hosted {
            self.file_states.insert(file_id, state);
            joined.push(part);
        }
        if !joined.is_empty() {
            for part in &joined {
                self.codebase.mark_entries_written(part);
            }
            self.codebase.join(joined);
            self.codebase.populate_derived_maps();
        }
        match references {
            Some(references) => {
                self.native_symbol_references = Shared::new(references.native.into_owned());
                self.external_symbol_references = Shared::new(references.external.into_owned());
                self.late_symbol_references = Shared::new(references.late.into_owned());
            }
            None => {
                self.native_symbol_references = Shared::clone(&plain.native_symbol_references);
                self.external_symbol_references = Shared::clone(&plain.external_symbol_references);
                self.late_symbol_references = Shared::clone(&plain.late_symbol_references);
            }
        }
        self.pass_reads = or_plain(pass_reads, &plain.pass_reads);
        self.codebase_issues = or_plain(codebase_issues, &plain.codebase_issues);
        self.lifecycle_issues = or_plain(lifecycle_issues, &plain.lifecycle_issues);
        self.namespace_classes = or_plain(namespace_classes, &plain.namespace_classes);
        self.changing_members = or_plain(changing_members, &plain.changing_members);
        self.extern_namespaces = or_plain(extern_namespaces, &plain.extern_namespaces);
        self.declared_returns = or_plain(declared_returns, &plain.declared_returns);
        self.class_logs = or_plain(class_logs, &plain.class_logs);
        self.codebase_scan_files = codebase_scan_files
            .into_iter()
            .filter_map(|(file_id, scan)| {
                Some((file_id, CodebaseScanFile::restored(self.database.get(&file_id).ok()?, scan)))
            })
            .collect();
        self.refinements = refinements.into_owned();
        self.drop_stale_effects();
    }

    /// Takes in that the compiled files of `classes`, each a lowercase class name, changed: starts again each extension
    /// interpreter that loaded one or failed to, since PHP declares a class once, and gives up what the last analysis found
    /// in each file whose extension callbacks read one, and in each file that declares one when the pass's reads read
    /// one, so the next [`analyze_incremental()`](Self::analyze_incremental) given the returned files
    /// analyzes them again. A callback reads every class its worker loaded before it ran.
    ///
    /// # Errors
    ///
    /// Returns an error when the external analyzer failed to start.
    pub fn reload_classes(&mut self, classes: &HashSet<Word>) -> Result<Vec<FileId>, OrchestratorError> {
        if classes.is_empty() {
            return Ok(Vec::new());
        }

        let names: Vec<&[u8]> = classes.iter().map(Word::as_bytes).collect();
        self.plugin_registry
            .reload_external_workers_holding(&names)
            .map_err(mago_analyzer::error::AnalysisError::from)?;
        let declaring: HashSet<FileId> = if self.class_logs.read_any(&self.pass_reads, classes) {
            self.codebase
                .class_likes
                .values()
                .filter(|class| classes.contains(&mago_word::ascii_lowercase_word(class.original_name.as_bytes())))
                .map(|class| class.span.file_id)
                .collect()
        } else {
            HashSet::default()
        };

        let logs = &self.class_logs;
        Ok(self
            .file_states
            .iter_mut()
            .filter(|(file_id, state)| declaring.contains(file_id) || logs.read_any(&state.reads.extension, classes))
            .map(|(file_id, state)| {
                state.content_hash = [0; 16];
                *file_id
            })
            .collect())
    }

    /// Gives each method of the populated `codebase` that takes its return from its body, unless a file of `skipped`
    /// declares it, the return it declares, which the analysis then replaces with what its body returns, as an
    /// analysis from scratch does: a file `scanned` gave it just now, and any other file's comes from its last scan.
    /// Forgets the Inherits edges of the class-likes each changed file declared before, so population records the
    /// edges of the class-likes it declares now, and a class-like the edit removed leaves none.
    fn forget_inherits_of_changed_files(
        &self,
        references: &mut SymbolReferences,
        new_file_scans: &[(FileId, CodebaseMetadata)],
    ) {
        for (file_id, _) in new_file_scans {
            if let Some(state) = self.file_states.get(file_id) {
                references.remove_inherits_of_class_likes(&state.entry_keys.class_like_names);
            }
        }
    }

    fn declare_body_returns(
        &mut self,
        codebase: &mut CodebaseMetadata,
        scanned: impl Fn(&FileId) -> bool,
        skipped: &HashSet<FileId>,
    ) {
        // A method whose return comes from its body is one declared before, or one this pass wrote.
        let marked: HashMap<(Word, Word), FileId> = self
            .declared_returns
            .keys()
            .chain(codebase.written_function_likes())
            .filter_map(|key| Some((*key, codebase.function_likes.get(key)?)))
            .filter(|(_, method)| method.return_from_body.is_some())
            .map(|(key, method)| (key, method.span.file_id))
            .collect();
        self.declared_returns.retain(|key, _| marked.contains_key(key));
        for (key, file_id) in marked {
            if skipped.contains(&file_id) {
                continue;
            }

            let Some(method) = codebase.function_likes.get_mut(&key) else {
                continue;
            };
            if scanned(&file_id) {
                self.declared_returns.insert(key, method.return_type_metadata.clone());
            } else if let Some(declared) = self.declared_returns.get(&key) {
                method.return_type_metadata.clone_from(declared);
            }
        }
    }

    /// Updates the database for a new analysis run.
    ///
    /// Call this before [`analyze_incremental()`](Self::analyze_incremental) with the
    /// updated database that reflects file changes.
    pub fn update_database(&mut self, database: ReadDatabase) {
        self.database = database;
        self.database.extend(self.autoloaded.iter().cloned());
    }

    /// Runs the external node-analysis hooks only in `files` from the next analysis on, or in every
    /// file with `None`. A node-analysis hook reports issues in the file it inspects, so a caller that
    /// reports only some files' issues skips the hooks everywhere else.
    pub fn set_node_analysis_files(&mut self, files: Option<HashSet<FileId>>) {
        self.node_analysis_files = files;
    }

    /// Returns whether the service has been initialized (initial full analysis completed).
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Returns a reference to the current codebase metadata, which stays empty until the first analysis.
    #[must_use]
    pub fn codebase(&self) -> &CodebaseMetadata {
        &self.codebase
    }

    /// The symbol references of the last analysis: its native, external and late parts.
    #[must_use]
    pub fn symbol_references(&self) -> SymbolReferenceParts<'_> {
        SymbolReferenceParts::new(
            &self.native_symbol_references,
            &self.external_symbol_references,
            &self.late_symbol_references,
        )
    }

    /// Returns a reference to the current database.
    #[must_use]
    pub fn database(&self) -> &ReadDatabase {
        &self.database
    }

    /// Reconstructs the full issue list from cached per-file issues and codebase-level issues.
    ///
    /// Returns `None` if no analysis has been run yet.
    #[must_use]
    pub fn last_issues(&self) -> Option<IssueCollection> {
        if !self.initialized {
            return None;
        }

        Some(self.collect_all_issues())
    }

    /// Returns cached per-file diagnostics for a specific file.
    ///
    /// This returns the issues from the last completed analysis run for the given file,
    /// without re-analyzing. Returns `None` if the file is not tracked or no analysis
    /// has been run yet.
    #[must_use]
    pub fn get_file_diagnostics(&self, file_id: &FileId) -> Option<&IssueCollection> {
        self.file_states.get(file_id).map(|state| &state.analysis_issues)
    }

    /// Returns the number of tracked source files.
    #[must_use]
    pub fn tracked_file_count(&self) -> usize {
        self.file_states.len()
    }

    /// Merges `new_file_scans` into `merged_codebase` and re-applies patches so member
    /// updates survive the remove/re-add of changed vendor entries.
    ///
    /// The apply pass only runs when at least one patch file is present in `new_file_scans`.
    /// In the incremental body-only path, that is true exactly when a vendor file changed
    /// this round (the `any_vendor_changed` force-rescan adds every patch into
    /// `changed_files`) or when a patch file's content itself changed (handled by a full
    /// reanalyze). When neither happens, the merged codebase already has every patch's
    /// contributions from a previous round; re-running the pass would only regenerate
    /// validation diagnostics that already live in `file_states` and let them accumulate.
    fn apply_scan_results(
        &self,
        merged_codebase: &mut CodebaseMetadata,
        new_file_scans: &[(FileId, CodebaseMetadata)],
    ) {
        let mut has_patch_in_scans = false;
        for (fid, codebase) in new_file_scans {
            merged_codebase.extend_ref(codebase);
            if !has_patch_in_scans && self.database.get(fid).is_ok_and(|f| f.file_type.is_patch()) {
                has_patch_in_scans = true;
            }
        }
        if has_patch_in_scans {
            merged_codebase.apply_patches_pass();
        }
    }

    /// Distributes codebase-level issues into per-file caches based on their primary annotation's file ID.
    ///
    /// Issues that cannot be attributed to a tracked file (no primary annotation, zero file ID,
    /// or file not in `file_states`) are stored in `self.codebase_issues` as orphans.
    fn distribute_codebase_issues(&mut self, issues: IssueCollection) {
        for issue in issues {
            let file_id = issue
                .annotations
                .iter()
                .find(|a| a.kind.is_primary())
                .map(|a| a.span.file_id)
                .filter(|fid| !fid.is_zero());

            if let Some(fid) = file_id
                && let Some(state) = self.file_states.get_mut(&fid)
            {
                state.codebase_issues.push(issue);
                continue;
            }

            self.codebase_issues.push(issue);
        }
    }

    /// Assembles the full issue list from codebase-level issues + all per-file cached issues.
    ///
    /// This avoids storing a separate snapshot by reconstructing on demand. A scan reports the before-analysis hooks'
    /// issues and each file's parse errors alone, whichever analysis left the state it rechecked.
    fn collect_all_issues(&self) -> IssueCollection {
        let mut states = self.file_states.iter().collect::<Vec<_>>();
        states.sort_unstable_by_key(|(file_id, _)| **file_id);
        if self.scan_only {
            let mut issues = self.lifecycle_issues.clone();
            for (_, state) in states {
                issues.extend(state.parse_issues.iter().cloned());
            }

            return issues;
        }

        let total: usize = self.codebase_issues.len()
            + self.lifecycle_issues.len()
            + self
                .file_states
                .values()
                .map(|s| s.analysis_issues.len() + s.project_issues.len() + s.codebase_issues.len())
                .sum::<usize>();

        let mut issues = IssueCollection::default();
        issues.reserve(total);
        issues.extend(self.codebase_issues.iter().cloned());
        issues.extend(self.lifecycle_issues.iter().cloned());
        for (_, state) in states {
            if !state.analysis_issues.is_empty() {
                issues.extend(state.analysis_issues.iter().cloned());
            }

            if !state.project_issues.is_empty() {
                issues.extend(state.project_issues.iter().cloned());
            }

            if !state.codebase_issues.is_empty() {
                issues.extend(state.codebase_issues.iter().cloned());
            }
        }

        issues
    }

    /// Caches each analyzed file's effect summaries, writing each only where their blob's ID changed, after a pass
    /// that analyzed, which every such pass calls, and drops the effects solve unless the analysis keeps its name.
    fn store_effect_summaries(&mut self, mut summaries: HashMap<FileId, Vec<EffectSummary>>) {
        for (file_id, state) in &mut self.file_states {
            if let Some(file_summaries) = summaries.remove(file_id) {
                let file_summaries = EffectSummaries::of(file_summaries);
                if state.effect_summaries != file_summaries {
                    state.effect_summaries = file_summaries;
                }
            }
        }
        self.drop_stale_effects();
    }

    /// Drops the effects solve the service holds unless the analysis it holds now has the name the solve was made for.
    fn drop_stale_effects(&mut self) {
        if self.effects.get().is_some_and(|(name, _)| *name != self.effects_name(self.declarations_name())) {
            self.effects.take();
        }
    }

    /// The name of the effects solve over the analysis the service holds, whose declarations are named `declarations`,
    /// from every input [`Effects::solve`] reads: each file's declarations, which give each class its parents, its flags
    /// and its descendants, and each file's effect summaries, in file order, then the standard library's summaries.
    #[allow(clippy::little_endian_bytes)]
    fn effects_name(&self, declarations: ObjectId) -> ObjectId {
        let library = *self.library_summaries.get_or_init(|| {
            let summaries = self.library.as_ref().map_or(&[][..], |library| &library.effect_summaries);

            ObjectId::of_blob(&summaries_blob(summaries))
        });
        let mut states: Vec<(&FileId, &Shared<FileState>)> = self.file_states.iter().collect();
        states.sort_unstable_by_key(|(file_id, _)| **file_id);
        let mut summaries = Vec::with_capacity(states.len() * 40 + 32);
        for (file_id, state) in states {
            summaries.extend(file_id.as_u64().to_le_bytes());
            summaries.extend(state.effect_summaries.id.as_bytes());
        }
        summaries.extend(library.as_bytes());

        query_name(declarations, &summaries)
    }

    /// The name of the codebase's declarations: the hash of each file's declarations the standard library's codex
    /// doesn't hold, in file order, then the ID of the blob of the codex's, which a project-wide query's name starts
    /// from. A pass and a persist each take it once, and give it to each query they name.
    #[allow(clippy::little_endian_bytes)]
    fn declarations_name(&self) -> ObjectId {
        #[cfg(test)]
        self.declarations_names.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let library = self.library.as_ref().map(|library| &library.metadata.file_signatures);
        let mut signatures: Vec<(&FileId, &FileSignature)> = self
            .codebase
            .file_signatures
            .iter()
            .filter(|(file_id, _)| library.is_none_or(|held| !held.contains_key(*file_id)))
            .collect();
        signatures.sort_unstable_by_key(|(file_id, _)| **file_id);
        let mut bytes = Vec::with_capacity(signatures.len() * 24 + 32);
        for (file_id, signature) in signatures {
            bytes.extend(file_id.as_u64().to_le_bytes());
            bytes.extend(unit::declarations_hash(signature));
        }
        bytes.extend(self.library_declarations().as_bytes());

        ObjectId::of_blob(&bytes)
    }

    /// The ID of the blob of the declarations of each file of the standard library's codex, in file order, which no
    /// edit changes while the codex is loaded: the empty blob's with no codex.
    #[allow(clippy::little_endian_bytes)]
    fn library_declarations(&self) -> ObjectId {
        *self.library_declarations.get_or_init(|| {
            let mut signatures: Vec<(&FileId, &FileSignature)> =
                self.library.iter().flat_map(|library| library.metadata.file_signatures.iter()).collect();
            signatures.sort_unstable_by_key(|(file_id, _)| **file_id);
            let mut bytes = Vec::with_capacity(signatures.len() * 24);
            for (file_id, signature) in signatures {
                bytes.extend(file_id.as_u64().to_le_bytes());
                bytes.extend(unit::declarations_hash(signature));
            }

            ObjectId::of_blob(&bytes)
        })
    }

    /// The files of the project's test folders, its `autoload-dev` ones, in file order, which the too-wide members and
    /// the unused classes read.
    fn test_files(&self) -> Vec<FileId> {
        let mut test_files: Vec<FileId> = self
            .database
            .files()
            .filter(|file| file.folder_namespace == Some(FolderNamespace::Test))
            .map(|file| file.id)
            .collect();
        test_files.sort_unstable();

        test_files
    }

    /// The answer of a project-wide query over the analysis the service holds, whose declarations are named
    /// `declarations`: `held`, the one the service last computed or read, while the declarations, the reference graphs
    /// and `inputs`, the query's other inputs, stand, else the one the store holds under the analysis's name, `stored`
    /// of its answers, which needs graphs the store holds, else the answer of `compute`.
    fn answered<T>(
        &self,
        declarations: ObjectId,
        held: Option<&Held<T>>,
        stored: impl FnOnce(&StoredQueries) -> Option<(ObjectId, ObjectId)>,
        inputs: Vec<u8>,
        compute: impl FnOnce() -> T,
    ) -> Held<T>
    where
        T: StoredAnswer,
    {
        let graphs = [
            Shared::clone(&self.native_symbol_references),
            Shared::clone(&self.external_symbol_references),
            Shared::clone(&self.late_symbol_references),
        ];
        let [native, external, late] = &graphs;
        if let Some(held) = held.filter(|held| held.answers([native, external, late], declarations, &inputs)) {
            return held.clone();
        }
        let references = self
            .stored_references
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|stored| stored.holds([native, external, late]))
            .map(|stored| stored.id);
        let read = references.and_then(|references| {
            let queries = self.queries.lock().unwrap_or_else(PoisonError::into_inner);
            let store = queries.as_ref()?;

            store.answer::<T>(stored(store), answer_name(declarations, references, &inputs))
        });
        let answer = Arc::new(read.unwrap_or_else(compute));

        Held { answer, graphs, declarations, inputs }
    }

    /// The answer of a project-wide query [`Self::persist`] stores into `batch` beside `references`, the reference
    /// graphs it stores as the blob `references_id`, by the name of the analysis it answers and its blob: `held`, the
    /// one the service last computed or read, when it answers those graphs, the declarations the service holds, named
    /// `declarations`, and `inputs`, written unless it is `stored`, the store's, or else `stored` when it answers that
    /// analysis.
    fn stored_answer<T>(
        &self,
        declarations: ObjectId,
        held: Option<&Held<T>>,
        inputs: &[u8],
        references: [&Shared<SymbolReferences>; 3],
        references_id: ObjectId,
        stored: Option<(ObjectId, ObjectId)>,
        batch: &Batch<'_>,
    ) -> Result<Option<(ObjectId, ObjectId)>, OrchestratorError>
    where
        T: StoredAnswer,
    {
        let name = answer_name(declarations, references_id, inputs);
        match held {
            Some(held) if held.answers(references, declarations, inputs) => {
                let blob = match stored {
                    Some((stored, blob)) if stored == name => blob,
                    _ => held.answer.write(batch)?,
                };

                Ok(Some((name, blob)))
            }
            _ => Ok(stored.filter(|(stored, _)| *stored == name)),
        }
    }

    /// Runs PHP#'s project-wide passes over the analysis the service holds, which read every file, the ones its last
    /// pass skipped included: the effect rules' solve over every file's summaries, so a body edit reaches the getters of
    /// the files it skipped, and the too-wide and unused-class errors over every file's uses, which a scan analyzes
    /// none of. Each file keeps the issues reported in it, and an issue in no file joins the lifecycle issues. Only the
    /// analysis without the extension hosts runs them: the hosts' analysis takes their issues from it, spec section 27.
    fn check_project(&mut self) {
        let declarations = self.declarations_name();
        let solved = self.effects_over(declarations).issues(&self.codebase);
        let too_wide = if self.scan_only {
            IssueCollection::default()
        } else {
            let test_files = self.test_files();
            let held = self.answered(
                declarations,
                self.use_findings.as_ref(),
                |store| store.use_findings,
                file_ids(&test_files),
                || {
                    #[cfg(test)]
                    self.use_checks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                    (
                        too_wide_members(&self.codebase, self.symbol_references(), &test_files),
                        unused_classes(&self.codebase, self.symbol_references(), &test_files),
                    )
                },
            );
            let (too_wide, unused) = &*held.answer;
            let mut issues = too_wide.issues(&self.codebase);
            issues.extend(unused.issues(&self.codebase));
            self.use_findings = Some(held);

            issues
        };
        let mut issues: HashMap<FileId, IssueCollection> = HashMap::default();
        let mut in_no_file = IssueCollection::default();
        for issue in solved.into_iter().chain(too_wide) {
            match issue.primary_span() {
                Some(span) => issues.entry(span.file_id).or_default().push(issue),
                None => in_no_file.push(issue),
            }
        }
        self.lifecycle_issues.extend(in_no_file);
        for (file_id, state) in &mut self.file_states {
            let file_issues = issues.remove(file_id).unwrap_or_default();
            if state.project_issues != file_issues {
                state.project_issues = file_issues;
            }
        }
    }

    /// Gives each file of the analysis with the extension hosts the project-wide passes' issues `plain`, the analysis
    /// without them, holds for it, which [`Self::check_project`] ran.
    fn take_project_issues(&mut self, plain: &PlainLayer) {
        for (file_id, state) in &mut self.file_states {
            if let Some(plain_state) = plain.file_states.get(file_id)
                && state.project_issues != plain_state.project_issues
            {
                state.project_issues = plain_state.project_issues.clone();
            }
        }
    }

    /// What `pass`, a pass of the analysis without the extension hosts, gives its caller: after one that analyzed, the
    /// project-wide passes run over what it left, as [`Self::finished`] says.
    fn checked(&mut self, pass: Pass) -> AnalysisResult {
        if matches!(pass, Pass::Analyzed(_)) {
            self.check_project();
        }

        self.finished(pass)
    }

    /// What `pass` gives its caller once the states hold their project-wide issues: the result of a pass that analyzed,
    /// with every issue the service holds, or the result of one that found nothing to analyze, as it gave it.
    fn finished(&self, pass: Pass) -> AnalysisResult {
        match pass {
            Pass::Done(result) => result,
            Pass::Analyzed(mut result) => {
                result.issues = self.collect_all_issues();

                result
            }
        }
    }

    /// Caches the parse errors of each file this run analyzed, writing each only where it changed.
    fn store_parse_issues(&mut self, issues: HashMap<FileId, IssueCollection>) {
        for (file_id, file_issues) in issues {
            if let Some(state) = self.file_states.get_mut(&file_id)
                && state.parse_issues != file_issues
            {
                state.parse_issues = file_issues;
            }
        }
    }

    /// Caches the call targets of each file this run analyzed, writing each only where it changed.
    fn store_call_targets(&mut self, call_targets: HashMap<FileId, CallTargets>) {
        for (file_id, file_call_targets) in call_targets {
            if let Some(state) = self.file_states.get_mut(&file_id)
                && state.call_targets != file_call_targets
            {
                state.call_targets = file_call_targets;
            }
        }
    }

    /// Takes `state` as the state of the file `file_id`, as its analysis this run left it, writing into the state the
    /// service holds only each field whose value changed, so a state equal to it stays the entry a store last held.
    /// The effect summaries, project issues, parse issues and call targets stay, since this run's project passes,
    /// [`Self::store_parse_issues`] and [`Self::store_call_targets`] give each analyzed file all four.
    fn take_file_state(&mut self, file_id: FileId, state: FileState) {
        let Some(held) = self.file_states.get_mut(&file_id) else {
            self.file_states.insert(file_id, Shared::new(state));
            return;
        };
        if held.content_hash != state.content_hash {
            held.content_hash = state.content_hash;
        }
        if held.entry_keys != state.entry_keys {
            held.entry_keys = state.entry_keys;
        }
        if held.unreconciled_analysis_issues != state.unreconciled_analysis_issues {
            held.unreconciled_analysis_issues = state.unreconciled_analysis_issues;
        }
        if held.analysis_issues != state.analysis_issues {
            held.analysis_issues = state.analysis_issues;
        }
        if held.codebase_issues != state.codebase_issues {
            held.codebase_issues = state.codebase_issues;
        }
        if held.late_symbol_references != state.late_symbol_references {
            held.late_symbol_references = state.late_symbol_references;
        }
        if held.reads != state.reads {
            held.reads = state.reads;
        }
        if held.package_errors != state.package_errors {
            held.package_errors = state.package_errors;
        }
        match state.lowering_input {
            Some(input) => {
                held.lowering_input = Some(input);
                held.call_targets = CallTargets::default();
            }
            None if held.lowering_input.is_some() => held.release_lowering_input(),
            None => {}
        }
        if held.reaches_extension != state.reaches_extension {
            held.reaches_extension = state.reaches_extension;
        }
        if held.named_namespace_classes != state.named_namespace_classes {
            held.named_namespace_classes = state.named_namespace_classes;
        }
        if held.declared_class_likes != state.declared_class_likes {
            held.declared_class_likes = state.declared_class_likes;
        }
        if held.named_in_bounds != state.named_in_bounds {
            held.named_in_bounds = state.named_in_bounds;
        }
    }

    /// Caches the errors of each package's PHP# file this run summarized.
    fn store_package_errors(&mut self, mut errors: HashMap<FileId, IssueCollection>) {
        for (file_id, state) in &mut self.file_states {
            if let Some(file_errors) = errors.remove(file_id)
                && state.package_errors != file_errors
            {
                state.package_errors = file_errors;
            }
        }
    }

    fn refresh_late_reference_issues(&mut self) {
        if self.late_symbol_references.is_empty() {
            for state in self.file_states.values_mut() {
                if state.analysis_issues != state.unreconciled_analysis_issues {
                    state.analysis_issues = state.unreconciled_analysis_issues.clone();
                }
            }
            return;
        }

        let reconciler = LateSymbolReferenceIssueReconciler::new(&self.codebase, self.symbol_references());
        for state in self.file_states.values_mut() {
            let issues = reconciler.reconcile(state.unreconciled_analysis_issues.clone());
            if state.analysis_issues != issues {
                state.analysis_issues = issues;
            }
        }
    }

    /// Runs a full analysis from scratch.
    ///
    /// After this call, [`analyze_incremental()`](Self::analyze_incremental) can be used
    /// for subsequent runs.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when source scanning, codebase population, or per-file
    /// analysis fails.
    pub fn analyze(&mut self) -> Result<AnalysisResult, OrchestratorError> {
        let pass = self.analyze_files()?;
        let result = self.checked(pass);
        tracing::debug!(
            "Initial analysis: {} total issues ({} codebase-level)",
            result.issues.len(),
            self.codebase_issues.len(),
        );

        Ok(result)
    }

    /// [`Self::analyze`] but the project-wide passes, which [`Self::check_project`] runs, and the issues it collects.
    fn analyze_files(&mut self) -> Result<Pass, OrchestratorError> {
        let scan = Phase::start("scan");
        self.codebase_scan_unsent = false;
        self.codebase_scan_plan = self
            .plugin_registry
            .external_codebase_scan_plan()
            .map_err(mago_analyzer::error::AnalysisError::from)?
            .map(Arc::new);
        // The database holds the files the last analysis from scratch served. This one serves its own, as a cold run
        // does, so they leave it first: else the autoloader finds each one held, serves none, and the service forgets
        // them, and the server's next database lacks the files its issues point into.
        if !self.autoloaded.is_empty() {
            let served: HashSet<FileId> = std::mem::take(&mut self.autoloaded).iter().map(|file| file.id).collect();
            let mut database = ReadDatabase::empty();
            database.extend(self.database.files().filter(|file| !served.contains(&file.id)));
            self.database = database;
        }
        let source_files: Vec<_> = self.database.files().filter(|f| f.file_type != FileType::Builtin).collect();

        if source_files.is_empty() {
            tracing::info!("No source files found for analysis.");
            self.codebase_scan_files.clear();
            self.refinements.clear();
            self.plugin_registry
                .run_external_codebase_scan(Vec::new())
                .map_err(mago_analyzer::error::AnalysisError::from)?;
            let (codebase, native_symbol_references) = (self.prelude)();
            self.prelude_entries = codebase.shared_entries();
            self.codebase = codebase;
            self.native_symbol_references = Shared::new(native_symbol_references);
            self.external_symbol_references = Shared::default();
            self.late_symbol_references = Shared::default();
            self.initialized = true;
            return Ok(Pass::Done(AnalysisResult::new(SymbolReferences::new())));
        }

        let parser_settings = self.parser_settings;
        let php_version = self.settings.version;
        let codebase_scan_plan = self.codebase_scan_plan.clone();
        let autoloader = self.autoloader.clone();
        let compiling_bar =
            self.use_progress_bars.then(|| create_progress_bar(0, "📚 Compiling", ProgressBarTheme::Blue));
        let settings = ScanSettings { parser: parser_settings, php_version, reach: autoloader.is_some() };
        let reach = settings.reach;
        // Another analysis's first scan of a file stands for this one's when it scanned the same file with the same
        // settings, and the scans this analysis makes stay for the next when it keeps them.
        let given = self.take_scans();
        let given = Mutex::new(if given.settings == Some(settings) { given.files } else { HashMap::default() });
        let keeping = self.keeps_scans;
        let kept = Mutex::new(HashMap::default());
        let scan_files = |files: Vec<Arc<File>>| {
            if let Some(compiling_bar) = &compiling_bar {
                compiling_bar.inc_length(files.len() as u64);
            }
            let taken: Vec<Option<Scan>> = {
                let mut given = given.lock().unwrap_or_else(PoisonError::into_inner);
                files.iter().map(|file| given.remove(&file.id)).collect()
            };

            files
                .into_par_iter()
                .zip(taken)
                .map_init(LocalArena::new, |arena, (file, taken)| {
                    let content_hash = file.source_hash();
                    let (metadata, codebase_scan, namespace_classes, reached) =
                        match taken.filter(|scan| scan.file == file) {
                            Some(Scan { metadata, namespace_classes, reached, .. }) => {
                                let codebase_scan = codebase_scan_plan
                                    .as_deref()
                                    .map(|plan| plan.capture(&file, &metadata))
                                    .transpose()?
                                    .flatten();

                                (metadata, codebase_scan, namespace_classes, reached)
                            }
                            None => {
                                let scanned = scan_file(
                                    arena,
                                    &file,
                                    parser_settings,
                                    php_version,
                                    codebase_scan_plan.as_deref(),
                                    &NamespaceClasses::default(),
                                    &ExternNamespaces::default(),
                                    reach,
                                )?;
                                arena.reset();

                                scanned
                            }
                        };
                    if keeping {
                        let scan = Scan {
                            file: Arc::clone(&file),
                            metadata: metadata.clone(),
                            namespace_classes: namespace_classes.clone(),
                            reached: reached.clone(),
                        };
                        kept.lock().unwrap_or_else(PoisonError::into_inner).insert(file.id, scan);
                    }
                    if let Some(compiling_bar) = &compiling_bar {
                        compiling_bar.inc(1);
                    }

                    Ok(((file, content_hash, metadata, codebase_scan, namespace_classes), reached))
                })
                .collect::<Result<Vec<_>, ExternalAnalyzerError>>()
        };
        // The prelude decodes while the files scan, so no copy of it outlives an analysis.
        let ((mut merged_codebase, mut symbol_references), scans) =
            rayon::join(self.prelude, || scan_files(source_files));
        self.prelude_entries = merged_codebase.shared_entries();
        if let Some(library) = &self.library {
            merged_codebase.extend(library.metadata.clone());
            for file in
                self.database.files().filter(|file| file.is_standard_library && file.file_type == FileType::Builtin)
            {
                merged_codebase.name_file(file.id, &file.name);
            }
        }
        let (mut per_file_results, reached): (Vec<FileScan>, Vec<WordSet>) = scans?.into_iter().unzip();
        if let Some(autoloader) = &autoloader {
            // A vendor file another analysis of the run served is the one this one serves, as the file it scanned.
            let held = |file_id: FileId| {
                given.lock().unwrap_or_else(PoisonError::into_inner).get(&file_id).map(|scan| Arc::clone(&scan.file))
            };
            self.autoloaded = autoload(
                autoloader,
                &self.database,
                &merged_codebase,
                &mut per_file_results,
                reached,
                held,
                scan_files,
            )?;
            self.database.extend(self.autoloaded.iter().cloned());
        }
        if let Some(compiling_bar) = compiling_bar {
            remove_progress_bar(&compiling_bar);
        }
        // A scan another analysis gave for a file this one doesn't hold, or holds otherwise, stands for nothing.
        drop(given);
        if keeping {
            self.scans =
                Scans { settings: Some(settings), files: kept.into_inner().unwrap_or_else(PoisonError::into_inner) };
        }

        // The standard library's codex counts as one more scanned file. Its own names resolved when it was released,
        // against its own files, so nothing here scans it again.
        let library = self.library.as_deref().map(|library| &library.metadata);
        let scanned = || per_file_results.iter().map(|(_, _, metadata, _, _)| metadata).chain(library);
        // A class-like's name never depends on how names resolve, so the first scan finds every class-like that wins
        // over a default class-like, and the files that name one are scanned again against them.
        self.namespace_classes =
            self.namespace_classes_of(per_file_results.iter().flat_map(|(_, _, metadata, _, _)| declared_in(metadata)));
        // An extension changes only as a whole analysis runs again, so the members that change their receiver stay.
        self.changing_members = ChangingMembers::new(scanned().flat_map(receiver_changing_members));
        // A namespace a `.sharp` file gives a library's classes, spec section 23, changes what a class name means in
        // every PHP# file, so each is scanned again against them.
        self.extern_namespaces = ExternNamespaces::new(extern_namespace_classes(&scanned().collect::<Vec<_>>()));
        self.rescan(&mut per_file_results)?;

        self.codebase_scan_files = per_file_results
            .iter_mut()
            .filter_map(|(file, _, _, codebase_scan, _)| codebase_scan.take().map(|scan| (file.id, scan)))
            .collect();
        resolve_member_reads(self.codebase_scan_files.values_mut(), || {
            let mut scan = merged_codebase.clone();
            for (_, _, metadata, _, _) in &per_file_results {
                scan.extend(metadata.clone());
            }

            scan
        })
        .map_err(mago_analyzer::error::AnalysisError::from)?;
        let refinements = self
            .plugin_registry
            .run_external_codebase_scan(self.codebase_scan_files.values().cloned().collect())
            .map_err(mago_analyzer::error::AnalysisError::from)?;
        self.refinements = by_file(&refinements);
        apply_refinements(
            refinements,
            per_file_results.iter_mut().map(|(file, _, metadata, _, _)| (file.id, metadata)),
        )
        .map_err(mago_analyzer::error::AnalysisError::from)?;
        scan.end();

        let populate = Phase::start("populate");
        let staged: Vec<_> = per_file_results
            .into_iter()
            .map(|(file, content_hash, metadata, _, named)| {
                let declared_keys = metadata.extract_owned_keys(&metadata);
                let declared = declared_in(&metadata);
                let bounds = named_in_bounds(&metadata);
                merged_codebase.extend(metadata);
                (file.id, content_hash, declared_keys, named, declared, bounds)
            })
            .collect();
        merged_codebase.apply_patches_pass();

        populate_codebase(&mut merged_codebase, &mut symbol_references, WordSet::default(), HashSet::default());
        let merged_aliases =
            merged_codebase.class_like_alias_declarations().map(|(alias, _, span)| (alias, span.file_id)).collect();
        let mut file_states: HashMap<FileId, Shared<FileState>> = HashMap::default();
        for (file_id, content_hash, mut entry_keys, named_namespace_classes, declared_class_likes, named_in_bounds) in
            staged
        {
            retain_owned_keys(&mut entry_keys, file_id, &merged_codebase, &merged_aliases);
            file_states.insert(
                file_id,
                Shared::new(FileState {
                    content_hash,
                    call_targets: CallTargets::default(),
                    entry_keys,
                    unreconciled_analysis_issues: IssueCollection::default(),
                    analysis_issues: IssueCollection::default(),
                    parse_issues: IssueCollection::default(),
                    codebase_issues: IssueCollection::default(),
                    late_symbol_references: SymbolReferences::new(),
                    reads: AnalysisReads::default(),
                    effect_summaries: EffectSummaries::of(Vec::new()),
                    project_issues: IssueCollection::default(),
                    package_errors: IssueCollection::default(),
                    lowering_input: None,
                    reaches_extension: false,
                    named_namespace_classes,
                    declared_class_likes,
                    named_in_bounds,
                }),
            );
        }
        self.declare_body_returns(&mut merged_codebase, |_| true, &HashSet::default());
        populate.end();

        let SelectiveAnalysisOutput {
            result: analysis_result,
            native_symbol_references,
            external_symbol_references,
            late_symbol_references,
            late_symbol_references_by_file,
            mut reads_by_file,
            pass_reads,
            class_logs,
            per_file_issues,
            per_file_parse_issues,
            per_file_call_targets,
            snapshots,
            codebase_issues: all_codebase_issues,
            per_file_effect_summaries,
            per_file_package_errors,
            lowering_inputs,
        } = self.run_analyzer_selective(
            &mut merged_codebase,
            symbol_references,
            &self.settings,
            &HashSet::default(),
            self.keeps_lowering_inputs,
        )?;
        self.analyzed_files = per_file_issues.keys().copied().collect();
        self.last_change = None;
        #[cfg(not(target_arch = "wasm32"))]
        self.checked_laws.clear();
        self.take_pass_reads(pass_reads, true);
        self.class_logs.extend(class_logs);
        self.external_symbol_references =
            kept_when_equal(std::mem::take(&mut self.external_symbol_references), external_symbol_references);
        self.late_symbol_references =
            kept_when_equal(std::mem::take(&mut self.late_symbol_references), late_symbol_references);
        self.native_symbol_references =
            kept_when_equal(std::mem::take(&mut self.native_symbol_references), native_symbol_references);
        self.lifecycle_issues = analysis_result.issues.clone();
        self.analysis_snapshots = snapshots.into_iter().map(|snapshot| (snapshot.file_id(), snapshot)).collect();

        // Distribute codebase issues to per-file caches.
        self.file_states = file_states;
        self.codebase_issues = IssueCollection::default();
        self.distribute_codebase_issues(all_codebase_issues);

        for (file_id, issues) in per_file_issues {
            if let Some(state) = self.file_states.get_mut(&file_id) {
                state.unreconciled_analysis_issues = issues.clone();
                state.analysis_issues = issues;
                state.late_symbol_references =
                    late_symbol_references_by_file.get(&file_id).cloned().unwrap_or_default();
                state.reads = reads_by_file.remove(&file_id).unwrap_or_default();
            }
        }
        for (file_id, (input, reaches_extension)) in lowering_inputs {
            if let Some(state) = self.file_states.get_mut(&file_id) {
                state.lowering_input = Some(input);
                state.call_targets = CallTargets::default();
                state.reaches_extension = reaches_extension;
            }
        }
        self.store_effect_summaries(per_file_effect_summaries);
        self.store_package_errors(per_file_package_errors);
        self.store_parse_issues(per_file_parse_issues);
        self.store_call_targets(per_file_call_targets);

        self.codebase = merged_codebase;
        self.refresh_late_reference_issues();
        self.initialized = true;

        Ok(Pass::Analyzed(analysis_result))
    }

    /// Scans again each of `files` that names a class-like [`Self::namespace_classes`] holds, and every PHP# file when
    /// a `.sharp` file gives a library's classes a namespace, so each of their names resolves against those classes.
    fn rescan(&self, files: &mut [FileScan]) -> Result<(), ExternalAnalyzerError> {
        let namespace_classes = &self.namespace_classes;
        let extern_namespaces = &self.extern_namespaces;
        files
            .par_iter_mut()
            .filter(|(file, _, _, _, named)| {
                named.iter().any(|name| namespace_classes.contains(name.as_bytes()))
                    || (!extern_namespaces.is_empty() && file.name.ends_with(b".sharp"))
            })
            .try_for_each_init(LocalArena::new, |arena, (file, _, metadata, codebase_scan, _)| {
                (*metadata, *codebase_scan, _, _) = scan_file(
                    arena,
                    file,
                    self.parser_settings,
                    self.settings.version,
                    self.codebase_scan_plan.as_deref(),
                    namespace_classes,
                    extern_namespaces,
                    false,
                )?;
                arena.reset();

                Ok(())
            })
    }

    /// The scan of the standard library's own files, as an analysis from scratch scans them: each file scanned, the
    /// files [`Self::rescan`] takes scanned again, and the refinements of the last analysis applied. A compile after an
    /// edit holds no scan of the files it didn't change, so the library's codex scans them all again.
    pub(crate) fn library_scan(&self) -> Result<CodebaseMetadata, OrchestratorError> {
        let reach = self.autoloader.is_some();
        let library: Vec<Arc<File>> = self
            .database
            .files()
            .filter(|file| file.file_type != FileType::Builtin && file.is_standard_library)
            .collect();
        let mut scans = library
            .into_par_iter()
            .map_init(LocalArena::new, |arena, file| {
                let (metadata, codebase_scan, named, _) = scan_file(
                    arena,
                    &file,
                    self.parser_settings,
                    self.settings.version,
                    self.codebase_scan_plan.as_deref(),
                    &NamespaceClasses::default(),
                    &ExternNamespaces::default(),
                    reach,
                )?;
                arena.reset();
                let content_hash = file.source_hash();

                Ok((file, content_hash, metadata, codebase_scan, named))
            })
            .collect::<Result<Vec<FileScan>, ExternalAnalyzerError>>()?;
        self.rescan(&mut scans)?;
        apply_refinements(
            self.refinements.values().flatten().cloned().collect(),
            scans.iter_mut().map(|(file, _, metadata, _, _)| (file.id, metadata)),
        )
        .map_err(mago_analyzer::error::AnalysisError::from)?;
        let mut scan = CodebaseMetadata::new();
        for (_, _, metadata, _, _) in scans {
            scan.extend(metadata);
        }

        Ok(scan)
    }

    /// Runs incremental analysis optimized for subsequent runs after file changes.
    ///
    /// # Arguments
    ///
    /// * `changed_hint` - Optional set of file IDs known to have changed (e.g. from
    ///   a file watcher). When provided, only these files are hashed to detect changes.
    ///   Files not in this set are assumed unchanged, avoiding O(all files) hashing.
    ///   Pass `None` to hash all files (correct but slower).
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError::General`] if `analyze()` has not been called yet, or when
    /// re-scanning, populator updates, or per-file analysis fails for the changed subset.
    pub fn analyze_incremental(
        &mut self,
        changed_hint: Option<&[FileId]>,
    ) -> Result<AnalysisResult, OrchestratorError> {
        let pass = self.recheck(changed_hint, &HashSet::default(), None, &CanonicalFolders::default())?;

        Ok(self.checked(pass))
    }

    /// [`Self::analyze_incremental`] but the project-wide passes, which [`Self::check_project`] runs, and the issues it
    /// collects, which also checks again each file of `again`, whose content may be unchanged, and takes the
    /// declarations and modules `carried` changed as changed since the last analysis too. Each vendor file it loads is
    /// classified with `folders`, the run's real paths.
    fn recheck(
        &mut self,
        changed_hint: Option<&[FileId]>,
        again: &HashSet<FileId>,
        carried: Option<PassChange>,
        folders: &CanonicalFolders,
    ) -> Result<Pass, OrchestratorError> {
        if !self.initialized {
            return Err(OrchestratorError::General(
                "analyze() must be called before analyze_incremental()".to_string(),
            ));
        }
        let scan_phase = Phase::start("scan");
        // What the last analysis gave the lowering holds for the files it saw, and this one may change any of them.
        for state in self.file_states.values_mut() {
            if state.lowering_input.is_some() {
                state.release_lowering_input();
            }
        }

        let source_files: Vec<_> = self.database.files().filter(|f| f.file_type != FileType::Builtin).collect();

        if source_files.is_empty() {
            tracing::info!("No source files found for analysis.");
            return Ok(Pass::Done(AnalysisResult::new(SymbolReferences::new())));
        }

        // The built-in files stay in the project, so the references their class-likes' population recorded stay too.
        let current_file_names: WordSet =
            self.database.files().map(|file| mago_word::word(file.name.as_ref())).collect();

        let mut changed_files = Vec::new();
        let mut unchanged_file_ids = Vec::with_capacity(source_files.len());
        let mut file_hashes: HashMap<FileId, [u8; 16]> = HashMap::default();

        // Detect deleted files (present in cache but no longer in database)
        let mut current_file_ids: HashSet<FileId> = source_files.iter().map(|f| f.id).collect();
        let deleted: Vec<(FileId, Shared<FileState>)> = self
            .file_states
            .iter()
            .filter(|(id, _)| !current_file_ids.contains(id))
            .map(|(id, state)| (*id, Shared::clone(state)))
            .collect();
        let deleted_count = deleted.len();
        if deleted_count > 0 {
            tracing::debug!("{} file(s) deleted since last run", deleted_count);
        }

        if let Some(hint) = changed_hint {
            let hint_set: HashSet<FileId> = hint.iter().copied().collect();

            for file in &source_files {
                if hint_set.contains(&file.id) || !self.file_states.contains_key(&file.id) {
                    let hash = file.source_hash();
                    file_hashes.insert(file.id, hash);

                    if let Some(prev_state) = self.file_states.get(&file.id) {
                        if prev_state.content_hash == hash && !again.contains(&file.id) {
                            unchanged_file_ids.push(file.id);
                            tracing::trace!(
                                "File unchanged (hash match despite watcher hint): {}",
                                mago_bytes::BytesDisplay(&file.name)
                            );
                        } else {
                            changed_files.push(file);
                            tracing::debug!("File changed: {}", mago_bytes::BytesDisplay(&file.name));
                        }
                    } else {
                        changed_files.push(file);
                        tracing::debug!("New file: {}", mago_bytes::BytesDisplay(&file.name));
                    }
                } else {
                    if let Some(prev_state) = self.file_states.get(&file.id) {
                        file_hashes.insert(file.id, prev_state.content_hash);
                    }

                    unchanged_file_ids.push(file.id);
                }
            }
        } else {
            let all_hashes: HashMap<FileId, [u8; 16]> = source_files
                .par_iter()
                .map(|file| {
                    let hash = file.source_hash();
                    (file.id, hash)
                })
                .collect();

            for file in &source_files {
                let current_hash = all_hashes[&file.id];
                file_hashes.insert(file.id, current_hash);

                if let Some(prev_state) = self.file_states.get(&file.id) {
                    if prev_state.content_hash == current_hash && !again.contains(&file.id) {
                        unchanged_file_ids.push(file.id);
                        tracing::trace!("File unchanged (cached): {}", mago_bytes::BytesDisplay(&file.name));
                    } else {
                        changed_files.push(file);
                        tracing::debug!("File changed (hash mismatch): {}", mago_bytes::BytesDisplay(&file.name));
                    }
                } else {
                    changed_files.push(file);
                    tracing::debug!("New file (not in cache): {}", mago_bytes::BytesDisplay(&file.name));
                }
            }
        }

        // A restored state's first analysis runs the hooks over it, which this process's extension hosts never saw.
        if changed_files.is_empty() && deleted_count == 0 && !self.codebase_scan_unsent {
            scan_phase.end();
            self.analyzed_files.clear();
            self.last_change = Some(PassChange::default());
            tracing::debug!("No files changed, reconstructing cached issues");
            let mut result = AnalysisResult::new(SymbolReferences::new());
            result.issues = self.collect_all_issues();
            return Ok(Pass::Done(result));
        }

        // When a vendor file changes, patch files that were unchanged by content must still be
        // re-scanned so `apply_patches_pass` runs against the updated vendor state. This
        // handles both class-method and free-function cases: a method (or function) removed from
        // the vendor makes the corresponding patch entry an orphan, which `apply_patches_pass`
        // already detects and reports.
        let any_vendor_changed = changed_files.iter().any(|f| f.file_type == FileType::Vendored);
        if any_vendor_changed {
            let source_files_by_id: HashMap<FileId, &_> = source_files.iter().map(|f| (f.id, f)).collect();
            let mut i = 0;
            while i < unchanged_file_ids.len() {
                if self.database.get(&unchanged_file_ids[i]).is_ok_and(|f| f.file_type.is_patch()) {
                    let fid = unchanged_file_ids.swap_remove(i);
                    if let Some(&file) = source_files_by_id.get(&fid) {
                        changed_files.push(file);
                    }
                } else {
                    i += 1;
                }
            }
        }

        let parser_settings = self.parser_settings;
        let php_version = self.settings.version;
        let codebase_scan_plan = self.codebase_scan_plan.clone();
        let reach = self.autoloader.is_some();
        let scan =
            |files: Vec<&Arc<File>>, namespace_classes: &NamespaceClasses, extern_namespaces: &ExternNamespaces| {
                files
                    .into_par_iter()
                    .map_init(LocalArena::new, |arena, file| {
                        let (metadata, codebase_scan, named, reached) = scan_file(
                            arena,
                            file,
                            parser_settings,
                            php_version,
                            codebase_scan_plan.as_deref(),
                            namespace_classes,
                            extern_namespaces,
                            reach,
                        )?;

                        arena.reset();

                        Ok(((file.id, metadata, codebase_scan, named), reached))
                    })
                    .collect::<Result<Vec<_>, mago_analyzer::external::ExternalAnalyzerError>>()
                    .map_err(mago_analyzer::error::AnalysisError::from)
            };
        let mut scans = scan(changed_files, &self.namespace_classes, &self.extern_namespaces)?;
        let (removed_class_likes, mut naming_removed) = self.removed_class_likes(
            scans.iter().map(|((file_id, metadata, _, _), _)| (*file_id, metadata)),
            &current_file_ids,
            &unchanged_file_ids,
        );
        // An alias or an `extern` changes what each file that names its target means, which the signature diff can't
        // see, so each unchanged file that references a changed alias or the target of a changed `extern`, as the last
        // analysis recorded it, is scanned again, as an edit of it is, and so is each file that declares an `extern` of
        // the same target, since the second declaration of a target is an error in its own file.
        let mut renamed: HashSet<(mago_word::Word, mago_word::Word)> = HashSet::default();
        for ((file_id, metadata, _, _), _) in &scans {
            let current: HashSet<_> =
                metadata.class_like_alias_declarations().map(|(alias, target, _)| (alias, target)).collect();
            let previous: HashSet<_> = self
                .file_states
                .get(file_id)
                .into_iter()
                .flat_map(|state| &state.entry_keys.class_like_aliases)
                .map(|(alias, target, _)| (*alias, *target))
                .collect();
            renamed.extend(current.symmetric_difference(&previous).map(|(alias, _)| (*alias, mago_word::empty_word())));
            let (externs_now, externs_before) = (externs_in(metadata, *file_id), externs_in(&self.codebase, *file_id));
            if externs_now != externs_before {
                renamed.extend(
                    externs_now
                        .iter()
                        .chain(&externs_before)
                        .filter_map(|declaration| extern_symbol(&self.codebase, declaration)),
                );
            }
        }
        for (file_id, state) in self.file_states.iter().filter(|(file_id, _)| !current_file_ids.contains(file_id)) {
            renamed.extend(
                state.entry_keys.class_like_aliases.iter().map(|(alias, _, _)| (*alias, mago_word::empty_word())),
            );
            renamed.extend(
                externs_in(&self.codebase, *file_id)
                    .iter()
                    .filter_map(|declaration| extern_symbol(&self.codebase, declaration)),
            );
        }
        // A patch's refinements are folded into the declarations it patches, so a patch whose content changed, or that
        // is gone, scans again the files that declare or name what it patched, before or after, and every patch file,
        // whose refinements the patches pass then folds into the fresh declarations again. A patch scanned again for a
        // vendor change alone holds what it held.
        let changed_patches: HashSet<FileId> = scans
            .iter()
            .map(|((file_id, _, _, _), _)| *file_id)
            .filter(|file_id| {
                self.database.get(file_id).is_ok_and(|file| file.file_type.is_patch())
                    && self.file_states.get(file_id).is_none_or(|state| state.content_hash != file_hashes[file_id])
            })
            .chain(self.file_states.keys().filter(|file_id| !current_file_ids.contains(file_id)).copied())
            .collect();
        let patched_in = |codebase: &CodebaseMetadata| -> Vec<(mago_word::Word, mago_word::Word)> {
            let patches = |file_id: FileId| changed_patches.contains(&file_id);
            codebase
                .patch_class_likes
                .iter()
                .filter(|(_, metadata)| patches(metadata.span.file_id))
                .map(|(name, _)| (*name, mago_word::empty_word()))
                .chain(
                    codebase
                        .patch_function_likes
                        .iter()
                        .filter(|(_, metadata)| patches(metadata.span.file_id))
                        .map(|(key, _)| reference_symbol(*key)),
                )
                .chain(
                    codebase
                        .patch_constants
                        .iter()
                        .filter(|(_, metadata)| patches(metadata.span.file_id))
                        .map(|(name, _)| (*name, mago_word::empty_word())),
                )
                .collect()
        };
        let mut patched: HashSet<(mago_word::Word, mago_word::Word)> = patched_in(&self.codebase).into_iter().collect();
        for ((_, metadata, _, _), _) in &scans {
            patched.extend(patched_in(metadata));
        }
        if !patched.is_empty() {
            let patching = self.files_naming(&patched);
            naming_removed.extend(unchanged_file_ids.iter().copied().filter(|file_id| {
                patching.contains(file_id) || self.database.get(file_id).is_ok_and(|file| file.file_type.is_patch())
            }));
        }
        if !renamed.is_empty() {
            let mut renaming = self.files_naming(&renamed);
            renaming.extend(
                self.codebase
                    .externs
                    .values()
                    .flatten()
                    .filter(|declaration| {
                        extern_symbol(&self.codebase, declaration).is_some_and(|symbol| renamed.contains(&symbol))
                    })
                    .map(|declaration| declaration.span.file_id),
            );
            naming_removed.extend(unchanged_file_ids.iter().copied().filter(|file_id| renaming.contains(file_id)));
        }
        // Population refuses a PHP# bound that names a missing type, and only a scan reads the bound again, so each
        // unchanged file with a bound that names a class-like a changed file now declares is scanned again too.
        let declared_class_likes: WordSet = scans
            .iter()
            .flat_map(|((_, metadata, _, _), _)| metadata.class_likes.keys())
            .map(|name| mago_word::ascii_lowercase_word(name.as_bytes()))
            .collect();
        let bounding = files_with_a_refused_bound(
            &self.codebase,
            unchanged_file_ids.iter().filter_map(|file_id| self.file_states.get(file_id)),
            &declared_class_likes,
        );
        naming_removed.extend(unchanged_file_ids.iter().copied().filter(|file_id| bounding.contains(file_id)));
        let rescanned: HashSet<FileId> = scans.iter().map(|((file_id, _, _, _), _)| *file_id).collect();
        let namespace_classes = self.namespace_classes_of(
            self.file_states
                .iter()
                .filter(|(file_id, _)| !rescanned.contains(file_id) && current_file_ids.contains(file_id))
                .flat_map(|(_, state)| state.declared_class_likes.iter().copied())
                .chain(scans.iter().flat_map(|((_, metadata, _, _), _)| declared_in(metadata))),
        );
        if namespace_classes != self.namespace_classes {
            let resolves_otherwise = |named: &[mago_word::Word]| {
                named.iter().any(|name| {
                    namespace_classes.contains(name.as_bytes()) != self.namespace_classes.contains(name.as_bytes())
                })
            };
            naming_removed.extend(unchanged_file_ids.iter().copied().filter(|file_id| {
                self.file_states.get(file_id).is_some_and(|state| resolves_otherwise(&state.named_namespace_classes))
            }));
            let (renaming, kept): (Vec<_>, Vec<_>) =
                std::mem::take(&mut scans).into_iter().partition(|((_, _, _, named), _)| resolves_otherwise(named));
            scans = kept;
            naming_removed.extend(renaming.into_iter().map(|((file_id, _, _, _), _)| file_id));
            self.namespace_classes = namespace_classes;
        }
        if self.extern_namespaces_changed(&scans, &current_file_ids) {
            self.extern_namespaces =
                ExternNamespaces::new(extern_namespace_classes(&[&self.codebase_after(&scans, &current_file_ids)]));
            let sharp: HashSet<FileId> =
                source_files.iter().filter(|file| file.name.ends_with(b".sharp")).map(|file| file.id).collect();
            naming_removed.extend(unchanged_file_ids.iter().copied().filter(|file_id| sharp.contains(file_id)));
            let (renaming, kept): (Vec<_>, Vec<_>) =
                std::mem::take(&mut scans).into_iter().partition(|((file_id, _, _, _), _)| sharp.contains(file_id));
            scans = kept;
            naming_removed.extend(renaming.into_iter().map(|((file_id, _, _, _), _)| file_id));
        }
        let extensions = self.changed_extensions(&scans, &current_file_ids);
        if !extensions.is_empty() {
            self.changing_members =
                ChangingMembers::new(receiver_changing_members(&self.codebase_after(&scans, &current_file_ids)));
            naming_removed.extend(self.files_calling(&extensions, &unchanged_file_ids));
        }
        if !naming_removed.is_empty() {
            unchanged_file_ids.retain(|file_id| !naming_removed.contains(file_id));
            scans.extend(scan(
                source_files.iter().filter(|file| naming_removed.contains(&file.id)).collect(),
                &self.namespace_classes,
                &self.extern_namespaces,
            )?);
        }
        if let Some(autoloader) = self.autoloader.clone() {
            let mut tried = WordSet::default();
            let mut reached: Vec<mago_word::Word> =
                scans.iter().flat_map(|(_, reached)| reached.iter().copied()).collect();
            loop {
                let mut served = Vec::new();
                for name in reached {
                    let declared = self.codebase.class_like_exists(name)
                        || scans.iter().any(|((_, metadata, _, _), _)| metadata.class_like_exists(name));
                    if !declared
                        && tried.insert(mago_word::ascii_lowercase_word(name.as_bytes()))
                        && let Some(file) = autoloader.load(name.as_bytes(), folders, |_| None)?
                        && self.database.get(&file.id).is_err()
                    {
                        served.push(file);
                    }
                }
                if served.is_empty() {
                    break;
                }

                for file in &served {
                    file_hashes.insert(file.id, file.source_hash());
                    current_file_ids.insert(file.id);
                }
                self.database.extend(served.iter().cloned());
                self.autoloaded.extend(served.iter().cloned());
                let round = scan(served.iter().collect(), &self.namespace_classes, &self.extern_namespaces)?;
                reached = round.iter().flat_map(|(_, reached)| reached.iter().copied()).collect();
                scans.extend(round);
            }
        }
        let mut named_by_file: HashMap<FileId, Vec<mago_word::Word>> = HashMap::default();
        let scans: Vec<_> = scans
            .into_iter()
            .map(|((file_id, metadata, codebase_scan, named), reached)| {
                named_by_file.insert(file_id, named);
                ((file_id, metadata, codebase_scan), reached)
            })
            .collect();
        let scanned_files: Vec<_> = scans.into_iter().map(|(scan, _)| scan).collect();

        let scan_state_changed = std::mem::take(&mut self.codebase_scan_unsent)
            || self.codebase_scan_files.keys().any(|file_id| !current_file_ids.contains(file_id))
            || scanned_files
                .iter()
                .any(|(file_id, _, snapshot)| snapshot.is_some() || self.codebase_scan_files.contains_key(file_id));
        if scan_state_changed {
            self.codebase_scan_files.retain(|file_id, _| current_file_ids.contains(file_id));
        }
        let mut new_file_scans = Vec::with_capacity(scanned_files.len());
        for (file_id, metadata, snapshot) in scanned_files {
            if scan_state_changed {
                self.codebase_scan_files.remove(&file_id);
                if let Some(snapshot) = snapshot {
                    self.codebase_scan_files.insert(file_id, snapshot);
                }
            }
            new_file_scans.push((file_id, metadata));
        }
        // Every selected file is rescanned so workers keep complete state, but refinements are installed only into files
        // that changed: an unchanged file's refinement is already part of the merged codebase, a refinement reads nothing
        // outside its own file, and a PHP# member read in an attribute resolves against the whole scan. So an unchanged
        // file's payload stays as it was, unless its attributes hold a member read: that one is resolved again against
        // the codebase with the changed files' scans in place of what they declared, and a payload it changes is a
        // change of the scan's state too.
        let changed: HashSet<FileId> = new_file_scans.iter().map(|(file_id, _)| *file_id).collect();
        let member_reads_changed = resolve_member_reads(self.codebase_scan_files.values_mut(), || {
            let mut scan = self.codebase.clone();
            for (file_id, state) in &self.file_states {
                if changed.contains(file_id) || !current_file_ids.contains(file_id) {
                    scan.remove_entries_by_keys(&state.entry_keys);
                }
            }
            for (_, metadata) in &new_file_scans {
                scan.extend(metadata.clone());
            }

            scan
        })
        .map_err(mago_analyzer::error::AnalysisError::from)?;
        self.refinements.retain(|file_id, _| current_file_ids.contains(file_id));
        let mut refined = HashSet::default();
        if scan_state_changed || member_reads_changed {
            let refinements = self
                .plugin_registry
                .run_external_codebase_scan(self.codebase_scan_files.values().cloned().collect())
                .map_err(mago_analyzer::error::AnalysisError::from)?;
            let mut scanned = by_file(&refinements);
            for file_id in &changed {
                let refinements = scanned.remove(file_id).unwrap_or_default();
                if self.refinements.get(file_id).map_or(&[][..], Vec::as_slice) != refinements.as_slice() {
                    refined.insert(*file_id);
                }
                self.refinements.insert(*file_id, refinements);
            }
            apply_refinements(refinements, new_file_scans.iter_mut().map(|(file_id, metadata)| (*file_id, metadata)))
                .map_err(mago_analyzer::error::AnalysisError::from)?;
        }
        scan_phase.end();
        let populate = Phase::start("populate");

        let mut diff = {
            let mut diff = CodebaseDiff::new();
            let mut old_sigs = CodebaseMetadata::new();
            let mut new_sigs = CodebaseMetadata::new();
            // Both sides name each member by the key the last analysis's references hold it under, so a change meets
            // every reference to what changed. A polyfill of a built-in declares nothing, so a change of it changes no
            // symbol, and the callers of the built-in stay as they are. A method that takes its return from its body,
            // as `declared` marks it, has a signature its body decides, so an edit of its body changes its signature.
            let keyed = |signature: &FileSignature, declared: &CodebaseMetadata| {
                let mut signature = signature.clone();
                signature.ast_nodes.retain(|node| !is_kept_built_in(&self.codebase, node));
                for node in &mut signature.ast_nodes {
                    for member in &mut node.children {
                        if member.is_function
                            && declared
                                .get_method(node.name, member.name)
                                .is_some_and(|method| method.return_from_body.is_some())
                        {
                            member.signature_hash = member.hash;
                        }
                        member.name = member_key(&self.codebase, node.name, member);
                    }
                }

                signature
            };

            for (file_id, metadata) in &new_file_scans {
                if let Some(old_sig) = self.codebase.get_file_signature(file_id) {
                    old_sigs.set_file_signature(*file_id, keyed(old_sig, &self.codebase));
                }
                if let Some(new_sig) = metadata.file_signatures.get(file_id) {
                    let new_sig = keyed(new_sig, metadata);
                    if refined.contains(file_id) {
                        diff.extend(CodebaseDiff::new().with_changed(new_sig.ast_nodes.iter().flat_map(|node| {
                            std::iter::once((node.name, mago_word::empty_word()))
                                .chain(node.children.iter().map(|child| (node.name, child.name)))
                        })));
                    }
                    new_sigs.set_file_signature(*file_id, new_sig);
                }
            }

            for &file_id in self.file_states.keys() {
                if !current_file_ids.contains(&file_id)
                    && let Some(sig) = self.codebase.get_file_signature(&file_id)
                {
                    old_sigs.set_file_signature(file_id, keyed(sig, &self.codebase));
                }
            }

            diff.extend(CodebaseDiff::between(&old_sigs, &new_sigs));
            // A removed class-like leaves the descendants of each class-like it extended, implemented or used, and the
            // set a sealed interface permits, so each of those changes for what reads it, as an added one changes it.
            diff.extend(
                CodebaseDiff::new().with_changed(
                    self.codebase
                        .class_likes
                        .iter()
                        .filter(|(name, _)| {
                            removed_class_likes.contains(&mago_word::ascii_lowercase_word(name.as_bytes()))
                        })
                        .flat_map(|(_, class_like)| {
                            class_like
                                .direct_parent_class
                                .iter()
                                .chain(&class_like.direct_parent_interfaces)
                                .chain(&class_like.used_traits)
                                .map(|parent| (*parent, mago_word::empty_word()))
                        }),
                ),
            );
            diff
        };

        // A module serves the files of its namespace and of each namespace below it, and the analyzer reads every module
        // beside each module, spec section 32, so a module that changed, before or after, re-analyzes those files.
        let mut changed_module_namespaces: WordSet = new_file_scans
            .iter()
            .flat_map(|(file_id, metadata)| {
                let before = self.file_states.get(file_id).map_or(&[][..], |state| &state.entry_keys.modules);
                let changed = before != metadata.modules;

                before.iter().chain(&metadata.modules).filter(move |_| changed)
            })
            .chain(
                self.file_states
                    .iter()
                    .filter(|(file_id, _)| !current_file_ids.contains(file_id))
                    .flat_map(|(_, state)| &state.entry_keys.modules),
            )
            .map(|module| mago_word::ascii_lowercase_word(module.namespace.as_bytes()))
            .collect();
        // An analysis with the extension hosts laid over the state the last pass left takes what that pass changed as
        // changed since its own last analysis, which that pass's writes already hold.
        if let Some(carried) = carried {
            diff.extend(carried.diff);
            changed_module_namespaces.extend(carried.modules);
        }
        let changed = CodebaseDiff::new().with_changed(diff.get_changed().iter().copied());
        let changed_modules = changed_module_namespaces.clone();

        let body_only = diff.get_changed().is_empty() && deleted_count == 0 && changed_module_namespaces.is_empty();

        if !body_only {
            for &file_id in &unchanged_file_ids {
                let Some(sig) = self.codebase.get_file_signature(&file_id) else {
                    continue;
                };

                for node in &sig.ast_nodes {
                    diff.add_keep_entry((node.name, mago_word::empty_word()));

                    for child in &node.children {
                        diff.add_keep_entry((node.name, member_key(&self.codebase, node.name, child)));
                    }
                }
            }
        }

        // Every symbol and member the scanned files declare, each member by the key the last analysis's references hold
        // it under, whose references the analysis of those files records again.
        let declared: HashSet<(mago_word::Word, mago_word::Word)> = new_file_scans
            .iter()
            .flat_map(|(_, metadata)| {
                let members = metadata.file_signatures.values().flat_map(|sig| &sig.ast_nodes).flat_map(|node| {
                    node.children.iter().map(|child| (node.name, member_key(&self.codebase, node.name, child)))
                });

                metadata
                    .function_likes
                    .keys()
                    .copied()
                    .chain(metadata.class_likes.keys().map(|name| (*name, mago_word::empty_word())))
                    .chain(metadata.constants.keys().map(|name| (*name, mago_word::empty_word())))
                    .chain(members)
            })
            .collect();

        if body_only {
            let mut merged_codebase = std::mem::take(&mut self.codebase);
            // Two-pass update: remove all old entries first, then add all new entries.
            for (file_id, _new_metadata) in &new_file_scans {
                if let Some(prev_state) = self.file_states.get(file_id) {
                    merged_codebase.remove_entries_by_keys(&prev_state.entry_keys);
                }
            }
            self.apply_scan_results(&mut merged_codebase, &new_file_scans);

            let files_to_skip: HashSet<FileId> = unchanged_file_ids.iter().copied().collect();
            let previous_native_symbol_references = std::mem::take(&mut self.native_symbol_references);
            let mut symbol_references = SymbolReferences::clone(&previous_native_symbol_references);
            symbol_references.retain_references_from_files(&current_file_names);
            self.forget_inherits_of_changed_files(&mut symbol_references, &new_file_scans);

            // Collect file names for file-level reference cleanup
            let changed_file_names: Vec<mago_word::Word> = new_file_scans
                .iter()
                .filter_map(|(file_id, _)| self.database.get(file_id).ok())
                .map(|file| mago_word::word(&file.name))
                .collect();

            symbol_references.remove_body_references_for_symbols(&declared, &changed_file_names);

            let scanned_classes = scanned_class_likes(&new_file_scans);
            let safe_symbols: WordSet =
                merged_codebase.class_likes.keys().copied().filter(|name| !scanned_classes.contains(name)).collect();
            populate_codebase_targeted(
                &mut merged_codebase,
                &mut symbol_references,
                safe_symbols,
                HashSet::default(),
                declared,
            );
            self.declare_body_returns(&mut merged_codebase, |_| true, &files_to_skip);
            populate.end();
            let SelectiveAnalysisOutput {
                result: mut analysis_result,
                native_symbol_references,
                external_symbol_references,
                late_symbol_references,
                mut late_symbol_references_by_file,
                mut reads_by_file,
                pass_reads,
                class_logs,
                mut per_file_issues,
                per_file_parse_issues,
                per_file_call_targets,
                snapshots,
                codebase_issues: new_codebase_issues,
                per_file_effect_summaries,
                per_file_package_errors,
                ..
            } = self.run_analyzer_selective(
                &mut merged_codebase,
                symbol_references,
                &self.settings,
                &files_to_skip,
                false,
            )?;
            self.take_pass_reads(pass_reads, files_to_skip.is_empty());
            self.class_logs.extend(class_logs);
            self.analyzed_files = per_file_issues.keys().copied().collect();
            self.last_change = Some(PassChange { deleted, diff: changed, modules: changed_modules });
            #[cfg(not(target_arch = "wasm32"))]
            self.forget_checked_laws();
            self.external_symbol_references =
                kept_when_equal(std::mem::take(&mut self.external_symbol_references), external_symbol_references);
            self.late_symbol_references =
                kept_when_equal(std::mem::take(&mut self.late_symbol_references), late_symbol_references);
            self.native_symbol_references =
                kept_when_equal(previous_native_symbol_references, native_symbol_references);
            self.lifecycle_issues = std::mem::take(&mut analysis_result.issues);
            self.analysis_snapshots.retain(|file_id, _| current_file_ids.contains(file_id));
            for snapshot in snapshots {
                self.analysis_snapshots.insert(snapshot.file_id(), snapshot);
            }

            // Drain codebase issues from metadata and distribute to changed files only.
            // Unchanged files keep their cached codebase_issues from previous runs.
            let changed_file_ids: HashSet<FileId> = new_file_scans.iter().map(|(fid, _)| *fid).collect();
            let re_analyzed_unchanged: Vec<FileId> = per_file_issues
                .keys()
                .filter(|file_id| self.file_states.contains_key(file_id) && !changed_file_ids.contains(file_id))
                .copied()
                .collect();

            // Clear codebase issues for every file analyzed in this generation.
            for (file_id, state) in self.file_states.iter_mut() {
                if !files_to_skip.contains(file_id) && !state.codebase_issues.is_empty() {
                    state.codebase_issues = IssueCollection::default();
                }
            }

            // Keep orphan codebase issues; distribute file-attributable ones.
            self.codebase_issues = IssueCollection::default();
            self.distribute_codebase_issues(new_codebase_issues);

            for file_id in re_analyzed_unchanged {
                if let Some(issues) = per_file_issues.remove(&file_id)
                    && let Some(state) = self.file_states.get_mut(&file_id)
                {
                    let late_symbol_references = late_symbol_references_by_file.remove(&file_id).unwrap_or_default();
                    let reads = reads_by_file.remove(&file_id).unwrap_or_default();
                    if state.unreconciled_analysis_issues != issues {
                        state.unreconciled_analysis_issues = issues.clone();
                    }
                    if state.analysis_issues != issues {
                        state.analysis_issues = issues;
                    }
                    if state.late_symbol_references != late_symbol_references {
                        state.late_symbol_references = late_symbol_references;
                    }
                    if state.reads != reads {
                        state.reads = reads;
                    }
                }
            }

            for (file_id, metadata) in new_file_scans {
                let content_hash = file_hashes[&file_id];
                let analysis_issues = per_file_issues.remove(&file_id).unwrap_or_default();
                // Owned keys (spans match merged) so a future touch of this file does
                // not clobber a rival file that won the tiebreak over this one.
                let entry_keys = metadata.extract_owned_keys(&merged_codebase);
                let codebase_issues =
                    self.file_states.get(&file_id).map(|s| s.codebase_issues.clone()).unwrap_or_default();
                let late_symbol_references = late_symbol_references_by_file.remove(&file_id).unwrap_or_default();
                self.take_file_state(
                    file_id,
                    FileState {
                        content_hash,
                        call_targets: CallTargets::default(),
                        entry_keys,
                        unreconciled_analysis_issues: analysis_issues.clone(),
                        analysis_issues,
                        parse_issues: IssueCollection::default(),
                        codebase_issues,
                        late_symbol_references,
                        reads: reads_by_file.remove(&file_id).unwrap_or_default(),
                        effect_summaries: EffectSummaries::of(Vec::new()),
                        project_issues: IssueCollection::default(),
                        package_errors: IssueCollection::default(),
                        lowering_input: None,
                        reaches_extension: false,
                        named_namespace_classes: named_by_file.remove(&file_id).unwrap_or_default(),
                        declared_class_likes: declared_in(&metadata),
                        named_in_bounds: named_in_bounds(&metadata),
                    },
                );
            }
            self.store_effect_summaries(per_file_effect_summaries);
            self.store_package_errors(per_file_package_errors);
            self.store_parse_issues(per_file_parse_issues);
            self.store_call_targets(per_file_call_targets);

            self.codebase = merged_codebase;
            self.refresh_late_reference_issues();

            return Ok(Pass::Analyzed(analysis_result));
        }

        let pass_reads = pass_reads(&self.pass_reads);
        let session = self.external_session();
        // The analyzer refuses a class-like whose full name is also a namespace (spec section 23), on either side, so a
        // file is analyzed again when a class-like it declares names the namespace of a class-like scanned again, or
        // lies in the namespace a class-like scanned again names. A namespace matches in any case, whatever case each
        // class-like's key keeps, spec section 24, so the names compare in lowercase.
        let namespaces_of = |name: &mago_word::Word| {
            let name = name.as_bytes();
            name.iter()
                .enumerate()
                .filter(|(_, byte)| **byte == b'\\')
                .map(|(end, _)| mago_word::ascii_lowercase_word(&name[..end]))
                .collect::<Vec<_>>()
        };
        // A class-like that is gone counts too, so its namespace and its name are checked as an added one's are.
        let scanned_classes = scanned_class_likes(&new_file_scans);
        let scanned_namespaces: WordSet =
            scanned_classes.iter().chain(&removed_class_likes).flat_map(namespaces_of).collect();
        let scanned_lowercase_class_likes: WordSet = scanned_classes
            .iter()
            .map(|name| mago_word::ascii_lowercase_word(name.as_bytes()))
            .chain(removed_class_likes.iter().copied())
            .collect();
        // Each signature the edit can reach, with its answer before the edit, so a signature that answers the same after
        // population sends none of its readers to analysis again.
        let answers_before: HashMap<SymbolIdentifier, u64> = self
            .native_symbol_references
            .get_invalid_symbols(&self.codebase, &diff)
            .0
            .into_iter()
            .filter(|symbol| !diff.get_changed().contains(symbol))
            .map(|symbol| (symbol, change_fingerprint(symbol, &self.codebase, &session)))
            .collect();

        let mut merged_codebase = std::mem::take(&mut self.codebase);

        for (file_id, prev_state) in &self.file_states {
            if !current_file_ids.contains(file_id) {
                merged_codebase.remove_entries_by_keys(&prev_state.entry_keys);
            }
        }

        // Two-pass update: remove all old entries first, then add all new entries.
        // This prevents ordering issues where adding a class from a new file and then
        // removing old entries from a different file could accidentally remove the
        // newly-added class (when a class moves between files).
        for (file_id, _new_metadata) in &new_file_scans {
            if let Some(prev_state) = self.file_states.get(file_id) {
                merged_codebase.remove_entries_by_keys(&prev_state.entry_keys);
            }
        }
        self.apply_scan_results(&mut merged_codebase, &new_file_scans);

        merged_codebase.safe_symbols.clear();
        merged_codebase.safe_symbol_members.clear();

        let (_, invalid_symbols) = merged_codebase.mark_safe_symbols(&diff, &self.native_symbol_references);

        let mut safe_symbols = std::mem::take(&mut merged_codebase.safe_symbols);
        safe_symbols.retain(|name| !scanned_classes.contains(name));
        let mut safe_symbol_members = std::mem::take(&mut merged_codebase.safe_symbol_members);
        safe_symbol_members.retain(|(class, _)| !scanned_classes.contains(class));

        let mut dirty_symbols: HashSet<(mago_word::Word, mago_word::Word)> = diff.get_changed().clone();
        dirty_symbols.extend(declared);

        let previous_native_symbol_references = std::mem::take(&mut self.native_symbol_references);
        let mut symbol_references = SymbolReferences::clone(&previous_native_symbol_references);
        symbol_references.retain_references_from_files(&current_file_names);
        self.forget_inherits_of_changed_files(&mut symbol_references, &new_file_scans);
        symbol_references.remove_dirty_symbol_references(&dirty_symbols);

        // The cascade's invalidated symbols populate again too, though their references stand.
        let mut populated_symbols = dirty_symbols.clone();
        populated_symbols.extend(invalid_symbols);
        populate_codebase_targeted(
            &mut merged_codebase,
            &mut symbol_references,
            safe_symbols,
            safe_symbol_members,
            populated_symbols,
        );
        let changed_symbols: HashSet<SymbolIdentifier> = diff
            .get_changed()
            .iter()
            .copied()
            .chain(
                answers_before
                    .iter()
                    .filter(|(symbol, answer)| {
                        merged_codebase
                            .function_likes
                            .get(*symbol)
                            .is_some_and(|method| method.return_from_body.is_some())
                            || change_fingerprint(**symbol, &merged_codebase, &session) != **answer
                    })
                    .map(|(symbol, _)| *symbol),
            )
            .collect();
        let readers_of_changed: HashSet<ReferenceOrigin> =
            changed_symbols.iter().flat_map(|symbol| previous_native_symbol_references.referrers_of(symbol)).collect();
        let reads_changed = |name: mago_word::Word, file_id: &FileId| {
            readers_of_changed.contains(&ReferenceOrigin::File(name))
                || merged_codebase.get_file_signature(file_id).is_some_and(|sig| {
                    sig.ast_nodes.iter().any(|node| {
                        readers_of_changed.contains(&ReferenceOrigin::Symbol((node.name, mago_word::empty_word())))
                            || node.children.iter().any(|child| {
                                readers_of_changed.contains(&ReferenceOrigin::Symbol((
                                    node.name,
                                    member_key(&merged_codebase, node.name, child),
                                )))
                            })
                    })
                })
        };
        let mut invalid_files = WordSet::default();
        // Each listing read records the answer it got, so a file runs again when the edited codebase answers one of its
        // listings apart from that, whatever codebase this service held before the edit.
        let answers: HashMap<Listing, u64> = unchanged_file_ids
            .iter()
            .filter_map(|file_id| self.file_states.get(file_id))
            .flat_map(|state| {
                state
                    .reads
                    .listings
                    .keys()
                    .chain(state.reads.extension.issues.listings.keys())
                    .chain(state.reads.extension.code.listings.keys())
            })
            .chain(pass_reads.listings.keys())
            .copied()
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|listing| (listing, listing.answer(&merged_codebase, &session)))
            .collect();
        let answered_apart = |(listing, answer): (&Listing, &u64)| answers.get(listing) != Some(answer);
        // Each symbol read records the answer it got too, the one value the worker received for its query, so a read of
        // a class two signature links from an edit runs nothing again while that class's own written form stays the same.
        let symbol_answers: HashMap<SymbolRead, u64> = unchanged_file_ids
            .iter()
            .filter_map(|file_id| self.file_states.get(file_id))
            .flat_map(|state| {
                state.reads.extension.issues.symbols.keys().chain(state.reads.extension.code.symbols.keys())
            })
            .chain(pass_reads.symbols.keys())
            .copied()
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|read| (read, read_answer(read, &merged_codebase, &session)))
            .collect();
        let symbol_answered_apart = |(read, answer): (&SymbolRead, &u64)| symbol_answers.get(read) != Some(answer);
        // Every file counts the before-analysis hooks' reads as its own, so a change to one runs every file again.
        let extension_read_changed =
            pass_reads.symbols.iter().any(symbol_answered_apart) || pass_reads.listings.iter().any(answered_apart);
        let in_changed_module_namespace = |name: &mago_word::Word| {
            changed_module_namespaces.contains(&mago_word::empty_word())
                || namespaces_of(name).iter().any(|namespace| changed_module_namespaces.contains(namespace))
        };
        for file_id in &unchanged_file_ids {
            let Ok(file) = self.database.get(file_id) else {
                continue;
            };
            let name = mago_word::word(file.name.as_ref());
            if reads_changed(name, file_id)
                || self.file_states.get(file_id).is_some_and(|state| {
                    extension_read_changed
                        || state
                            .reads
                            .listings
                            .iter()
                            .chain(&state.reads.extension.issues.listings)
                            .chain(&state.reads.extension.code.listings)
                            .any(answered_apart)
                        || state
                            .reads
                            .extension
                            .issues
                            .symbols
                            .iter()
                            .chain(&state.reads.extension.code.symbols)
                            .any(symbol_answered_apart)
                        || !changed_module_namespaces.is_empty()
                            && (!state.entry_keys.modules.is_empty()
                                || state
                                    .entry_keys
                                    .class_like_names
                                    .iter()
                                    .chain(&state.entry_keys.constant_names)
                                    .chain(
                                        state
                                            .entry_keys
                                            .function_like_keys
                                            .iter()
                                            .map(|(class, function)| if class.is_empty() { function } else { class }),
                                    )
                                    .any(in_changed_module_namespace))
                        || state.entry_keys.class_like_names.iter().any(|name| {
                            scanned_namespaces.contains(&mago_word::ascii_lowercase_word(name.as_bytes()))
                                || namespaces_of(name)
                                    .iter()
                                    .any(|namespace| scanned_lowercase_class_likes.contains(namespace))
                        })
                })
            {
                invalid_files.insert(name);
            }
        }
        let files_to_skip = self.files_to_skip(&unchanged_file_ids, &invalid_files);

        let reanalyzed_file_names: WordSet = new_file_scans
            .iter()
            .map(|(file_id, _)| *file_id)
            .chain(unchanged_file_ids.iter().copied().filter(|file_id| !files_to_skip.contains(file_id)))
            .filter_map(|file_id| self.database.get(&file_id).ok())
            .map(|file| mago_word::word(file.name.as_ref()))
            .collect();
        symbol_references.remove_references_from_files(&reanalyzed_file_names);

        // For files that will be re-analyzed (not skipped), remove their symbols from
        // safe_symbols/safe_symbol_members. When diff=true, the analyzer skips safe classes,
        // but since we replace per-file issues wholesale, skipped classes would lose their issues.
        // Only files in files_to_skip keep their cached issues; all others are fully re-analyzed.
        {
            let mut symbols_to_unsafify = Vec::new();
            let mut members_to_unsafify = Vec::new();

            for &file_id in &unchanged_file_ids {
                if !files_to_skip.contains(&file_id)
                    && let Some(sig) = merged_codebase.get_file_signature(&file_id)
                {
                    for node in &sig.ast_nodes {
                        symbols_to_unsafify.push(node.name);
                        for child in &node.children {
                            members_to_unsafify.push((node.name, member_key(&merged_codebase, node.name, child)));
                        }
                    }
                }
            }

            // Also clear for changed files (they are always re-analyzed).
            for (_file_id, metadata) in &new_file_scans {
                for &name in metadata.class_likes.keys() {
                    symbols_to_unsafify.push(name);
                }

                // Use file signature nodes (not metadata keys) for consistency with
                // how unchanged files are unsafified. File signature nodes use
                // (name, empty) for top-level symbols, matching safe_symbols format.
                // This differs from function_likes keys which use (empty, name) for
                // standalone functions.
                for sig in metadata.file_signatures.values() {
                    for node in &sig.ast_nodes {
                        symbols_to_unsafify.push(node.name);
                        for child in &node.children {
                            members_to_unsafify.push((node.name, member_key(&merged_codebase, node.name, child)));
                        }
                    }
                }
            }

            for name in symbols_to_unsafify {
                merged_codebase.safe_symbols.remove(&name);
            }
            for key in members_to_unsafify {
                merged_codebase.safe_symbol_members.remove(&key);
            }
        }
        let scanned: HashSet<FileId> = new_file_scans.iter().map(|(file_id, _)| *file_id).collect();
        self.declare_body_returns(&mut merged_codebase, |file_id| scanned.contains(file_id), &files_to_skip);
        populate.end();

        let SelectiveAnalysisOutput {
            result: mut analysis_result,
            native_symbol_references,
            external_symbol_references,
            late_symbol_references,
            mut late_symbol_references_by_file,
            mut reads_by_file,
            pass_reads,
            class_logs,
            mut per_file_issues,
            per_file_parse_issues,
            per_file_call_targets,
            snapshots,
            codebase_issues: new_codebase_issues,
            per_file_effect_summaries,
            per_file_package_errors,
            ..
        } = self.run_analyzer_selective(
            &mut merged_codebase,
            symbol_references,
            &self.settings,
            &files_to_skip,
            false,
        )?;
        self.analyzed_files = per_file_issues.keys().copied().collect();
        self.last_change = Some(PassChange { deleted, diff: changed, modules: changed_modules });
        #[cfg(not(target_arch = "wasm32"))]
        self.forget_checked_laws();
        self.take_pass_reads(pass_reads, files_to_skip.is_empty());
        self.class_logs.extend(class_logs);
        self.external_symbol_references =
            kept_when_equal(std::mem::take(&mut self.external_symbol_references), external_symbol_references);
        self.late_symbol_references =
            kept_when_equal(std::mem::take(&mut self.late_symbol_references), late_symbol_references);
        self.native_symbol_references = kept_when_equal(previous_native_symbol_references, native_symbol_references);
        self.lifecycle_issues = std::mem::take(&mut analysis_result.issues);
        self.analysis_snapshots.retain(|file_id, _| current_file_ids.contains(file_id));
        for snapshot in snapshots {
            self.analysis_snapshots.insert(snapshot.file_id(), snapshot);
        }

        self.file_states.retain(|id, _| current_file_ids.contains(id));

        let changed_file_ids: HashSet<FileId> = new_file_scans.iter().map(|(fid, _)| *fid).collect();
        let re_analyzed_unchanged: Vec<FileId> = per_file_issues
            .keys()
            .filter(|fid| self.file_states.contains_key(fid) && !changed_file_ids.contains(fid))
            .copied()
            .collect();

        // Clear codebase issues for files that were NOT skipped (their symbols were re-populated).
        // Files in files_to_skip keep their old codebase_issues intact.
        for (file_id, state) in self.file_states.iter_mut() {
            if !files_to_skip.contains(file_id) && !state.codebase_issues.is_empty() {
                state.codebase_issues = IssueCollection::default();
            }
        }

        // Distribute new codebase issues (from re-populated symbols) to per-file caches.
        self.codebase_issues = IssueCollection::default();
        self.distribute_codebase_issues(new_codebase_issues);

        for file_id in re_analyzed_unchanged {
            if let Some(issues) = per_file_issues.remove(&file_id)
                && let Some(state) = self.file_states.get_mut(&file_id)
            {
                let late_symbol_references = late_symbol_references_by_file.remove(&file_id).unwrap_or_default();
                let reads = reads_by_file.remove(&file_id).unwrap_or_default();
                if state.unreconciled_analysis_issues != issues {
                    state.unreconciled_analysis_issues = issues.clone();
                }
                if state.analysis_issues != issues {
                    state.analysis_issues = issues;
                }
                if state.late_symbol_references != late_symbol_references {
                    state.late_symbol_references = late_symbol_references;
                }
                if state.reads != reads {
                    state.reads = reads;
                }
            }
        }

        for (file_id, metadata) in new_file_scans {
            let content_hash = file_hashes[&file_id];
            let analysis_issues = per_file_issues.remove(&file_id).unwrap_or_default();
            // Owned keys (spans match merged) so a future touch of this file does
            // not clobber a rival file that won the tiebreak over this one.
            let entry_keys = metadata.extract_owned_keys(&merged_codebase);
            let codebase_issues = self.file_states.get(&file_id).map(|s| s.codebase_issues.clone()).unwrap_or_default();
            let late_symbol_references = late_symbol_references_by_file.remove(&file_id).unwrap_or_default();
            self.take_file_state(
                file_id,
                FileState {
                    content_hash,
                    call_targets: CallTargets::default(),
                    entry_keys,
                    unreconciled_analysis_issues: analysis_issues.clone(),
                    analysis_issues,
                    parse_issues: IssueCollection::default(),
                    codebase_issues,
                    late_symbol_references,
                    reads: reads_by_file.remove(&file_id).unwrap_or_default(),
                    effect_summaries: EffectSummaries::of(Vec::new()),
                    project_issues: IssueCollection::default(),
                    package_errors: IssueCollection::default(),
                    lowering_input: None,
                    reaches_extension: false,
                    named_namespace_classes: named_by_file.remove(&file_id).unwrap_or_default(),
                    declared_class_likes: declared_in(&metadata),
                    named_in_bounds: named_in_bounds(&metadata),
                },
            );
        }
        self.store_effect_summaries(per_file_effect_summaries);
        self.store_package_errors(per_file_package_errors);
        self.store_parse_issues(per_file_parse_issues);
        self.store_call_targets(per_file_call_targets);

        self.codebase = merged_codebase;
        self.refresh_late_reference_issues();

        Ok(Pass::Analyzed(analysis_result))
    }

    /// The class-likes that win over a default one, spec section 23: the ones the project's files declare, `declared`,
    /// each by its name as written and whether it is PHP#, and the standard library's, from its codex.
    fn namespace_classes_of(&self, declared: impl IntoIterator<Item = (Word, bool)>) -> NamespaceClasses {
        let library = self.library.iter().flat_map(|library| declared_in(&library.metadata));

        NamespaceClasses::new(declared.into_iter().chain(library))
    }

    fn extern_namespaces_changed<Snapshot>(
        &self,
        scans: &[IncrementalScan<Snapshot>],
        current_file_ids: &HashSet<FileId>,
    ) -> bool {
        let rescanned: HashSet<FileId> = scans
            .iter()
            .map(|((file_id, _, _, _), _)| *file_id)
            .chain(self.file_states.keys().filter(|file_id| !current_file_ids.contains(file_id)).copied())
            .collect();
        let declarations = |declarations: &mut dyn Iterator<Item = &ExternNamespaceMetadata>| {
            declarations.map(|declaration| (declaration.namespace, declaration.name)).collect::<HashSet<_>>()
        };
        let before = declarations(
            &mut self
                .codebase
                .extern_namespaces
                .iter()
                .filter(|declaration| rescanned.contains(&declaration.span.file_id)),
        );
        let after =
            declarations(&mut scans.iter().flat_map(|((_, metadata, _, _), _)| metadata.extern_namespaces.iter()));
        let given: HashSet<mago_word::Word> = self
            .codebase
            .extern_namespaces
            .iter()
            .filter_map(|declaration| self.codebase.extern_namespace_folder(declaration))
            .collect();

        before != after
            || rescanned
                .iter()
                .any(|file_id| self.codebase.folder(*file_id).is_some_and(|folder| given.contains(&folder)))
            || scans.iter().any(|((file_id, metadata, _, _), _)| {
                metadata.folder(*file_id).is_some_and(|folder| given.contains(&folder))
                    || self
                        .codebase
                        .extern_namespaces
                        .iter()
                        .any(|declaration| metadata.extern_namespace_folder(declaration).is_some())
            })
    }

    fn codebase_after<Snapshot>(
        &self,
        scans: &[IncrementalScan<Snapshot>],
        current_file_ids: &HashSet<FileId>,
    ) -> CodebaseMetadata {
        let scanned: HashSet<FileId> = scans.iter().map(|((file_id, _, _, _), _)| *file_id).collect();
        let mut codebase = self.codebase.clone();
        for (file_id, state) in &self.file_states {
            if scanned.contains(file_id) || !current_file_ids.contains(file_id) {
                codebase.remove_entries_by_keys(&state.entry_keys);
            }
        }
        for ((_, metadata, _, _), _) in scans {
            codebase.extend(metadata.clone());
        }

        codebase
    }

    fn changed_extensions<Snapshot>(
        &self,
        scans: &[IncrementalScan<Snapshot>],
        current_file_ids: &HashSet<FileId>,
    ) -> HashSet<mago_word::Word> {
        let names =
            |extensions: Vec<(Word, MethodIdentifier, Option<Word>)>| extensions.into_iter().map(|(name, _, _)| name);
        let mut changed = HashSet::default();
        for ((file_id, metadata, _, _), _) in scans {
            let (after, before) = (extensions_in(metadata, *file_id), extensions_in(&self.codebase, *file_id));
            if after != before {
                changed.extend(names(after).chain(names(before)));
            }
        }
        for file_id in self.file_states.keys().filter(|file_id| !current_file_ids.contains(file_id)) {
            changed.extend(names(extensions_in(&self.codebase, *file_id)));
        }

        changed.into_iter().map(|name| mago_word::ascii_lowercase_word(name.as_bytes())).collect()
    }

    fn files_calling(&self, members: &HashSet<mago_word::Word>, among: &[FileId]) -> HashSet<FileId> {
        among
            .iter()
            .copied()
            .filter(|file_id| {
                self.database.get(file_id).is_ok_and(|file| {
                    members.iter().any(|member| {
                        let member = member.as_bytes();
                        file.contents().windows(member.len()).any(|word| word.eq_ignore_ascii_case(member))
                    })
                })
            })
            .collect()
    }

    /// Each class-like, by its lowercase name, that the files `scanned` and the files no longer in `current` declared
    /// before this run and that no file `scanned` declares now, and the files of `unchanged` whose declarations name
    /// one. Population turns a class-like's name into an object type only while the class-like exists, and never turns
    /// it back, so each such file is scanned again, as an edit of it is, and populated from its own scan: a declaration
    /// that names the class-like, the class-like a class extends or implements, and a module's service binding.
    fn removed_class_likes<'scan>(
        &self,
        scanned: impl Iterator<Item = (FileId, &'scan CodebaseMetadata)>,
        current: &HashSet<FileId>,
        unchanged: &[FileId],
    ) -> (WordSet, HashSet<FileId>) {
        let mut gone_from: Vec<FileId> =
            self.file_states.keys().filter(|file_id| !current.contains(file_id)).copied().collect();
        let mut declared = WordSet::default();
        for (file_id, metadata) in scanned {
            gone_from.push(file_id);
            declared.extend(metadata.class_likes.keys().map(|name| mago_word::ascii_lowercase_word(name.as_bytes())));
        }
        let removed: WordSet = gone_from
            .iter()
            .filter_map(|file_id| self.file_states.get(file_id))
            .flat_map(|state| &state.entry_keys.class_like_names)
            .map(|name| mago_word::ascii_lowercase_word(name.as_bytes()))
            .filter(|name| !declared.contains(name))
            .collect();
        if removed.is_empty() {
            return (removed, HashSet::default());
        }
        let names_removed = |name: mago_word::Word| removed.contains(&mago_word::ascii_lowercase_word(name.as_bytes()));

        // A member's references come from its class-like, a function's from its name, and a closure's from its key.
        let (symbols, file_names) = self.native_symbol_references.get_signature_references_to_class_likes(&removed);
        let owners: WordSet =
            symbols.iter().map(|(symbol, member)| if symbol.is_empty() { *member } else { *symbol }).collect();
        let owner = |(scope, name): &(mago_word::Word, mago_word::Word)| if scope.is_empty() { *name } else { *scope };
        let binding_files: HashSet<FileId> = self
            .codebase
            .modules
            .iter()
            .filter(|module| {
                module.bindings.iter().any(|binding| {
                    binding
                        .service
                        .type_union
                        .get_all_child_nodes()
                        .into_iter()
                        .filter_map(TypeRef::named_class_like)
                        .any(names_removed)
                })
            })
            .map(|module| module.span.file_id)
            .collect();

        let naming = unchanged
            .iter()
            .copied()
            .filter(|file_id| {
                binding_files.contains(file_id)
                    || self.file_states.get(file_id).is_some_and(|state| {
                        let keys = &state.entry_keys;
                        keys.class_like_names.iter().chain(&keys.constant_names).any(|name| owners.contains(name))
                            || keys.function_like_keys.iter().any(|key| owners.contains(&owner(key)))
                    })
                    || self
                        .database
                        .get_ref(file_id)
                        .is_ok_and(|file| file_names.contains(&mago_word::word(file.name.as_ref())))
            })
            .collect();

        (removed, naming)
    }

    /// Analyzes a single file and returns both its issues and the
    /// [`AnalysisArtifacts`] (per-expression types, assertions, inferred
    /// returns, etc.) produced during analysis.
    ///
    /// Used by editor integrations that need precise type information at
    /// arbitrary cursor positions; LSP completion and hover both rely on
    /// this to answer "what's the type of `$obj` here?".
    #[must_use]
    pub fn analyze_file_with_artifacts(&self, file_id: FileId) -> Option<(IssueCollection, AnalysisArtifacts)> {
        let external_session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let file = self.database.get(&file_id).ok()?;

        let arena = LocalArena::new();
        let program = parse_file_with_settings(&arena, &file, self.parser_settings);
        let resolved_names = NameResolver::new(&arena).resolve_in(
            program,
            &self.namespace_classes,
            &self.changing_members,
            &self.extern_namespaces,
        );

        let mut issues = IssueCollection::new();
        if program.has_errors() {
            for error in program.errors.iter() {
                issues.push(Issue::from(error));
            }
        }

        let semantics_checker = SemanticsChecker::new(self.settings.version);
        let semantic_issues = semantics_checker.check(&file, program, &resolved_names);
        issues.extend(semantic_issues.iter().cloned());

        let mut analysis_result = AnalysisResult::new(SymbolReferences::new());
        let analyzer = self.file_analyzer(&arena, &file, &resolved_names, external_session.as_ref());

        let artifacts = match analyzer.analyze_with_artifacts(program, &mut analysis_result) {
            Ok(artifacts) => artifacts,
            Err(err) => {
                issues.push(Issue::error(format!("Analysis error: {err}")));
                return Some((issues, AnalysisArtifacts::new()));
            }
        };

        let analyzer_issues = drop_follow_on_issues(&file, program.errors, &semantic_issues, analysis_result.issues);
        if self.late_symbol_references.is_empty() {
            issues.extend(analyzer_issues);
        } else {
            issues.extend(
                LateSymbolReferenceIssueReconciler::new(&self.codebase, self.symbol_references())
                    .reconcile(analyzer_issues),
            );
        }
        Some((issues, artifacts))
    }

    /// Analyzes a single file synchronously, returning its issues.
    ///
    /// This is useful for LSP single-file analysis. It uses the current codebase
    /// state for type resolution but only reports issues for the specified file.
    pub fn analyze_file(&self, file_id: FileId) -> IssueCollection {
        let external_session = self.plugin_registry.has_external_analyzer().then(|| self.external_session());
        let Ok(file) = self.database.get(&file_id) else {
            tracing::error!("File with ID {:?} not found in database", file_id);
            return IssueCollection::default();
        };

        let arena = LocalArena::new();
        let program = parse_file_with_settings(&arena, &file, self.parser_settings);
        let resolved_names = NameResolver::new(&arena).resolve_in(
            program,
            &self.namespace_classes,
            &self.changing_members,
            &self.extern_namespaces,
        );

        let mut issues = IssueCollection::new();
        if program.has_errors() {
            for error in program.errors.iter() {
                issues.push(Issue::from(error));
            }
        }

        let semantics_checker = SemanticsChecker::new(self.settings.version);
        let semantic_issues = semantics_checker.check(&file, program, &resolved_names);
        issues.extend(semantic_issues.iter().cloned());

        let mut analysis_result = AnalysisResult::new(SymbolReferences::new());
        let analyzer = self.file_analyzer(&arena, &file, &resolved_names, external_session.as_ref());

        if let Err(err) = analyzer.analyze(program, &mut analysis_result) {
            issues.push(Issue::error(format!("Analysis error: {err}")));
        }

        let analyzer_issues = drop_follow_on_issues(&file, program.errors, &semantic_issues, analysis_result.issues);
        if self.late_symbol_references.is_empty() {
            issues.extend(analyzer_issues);
        } else {
            issues.extend(
                LateSymbolReferenceIssueReconciler::new(&self.codebase, self.symbol_references())
                    .reconcile(analyzer_issues),
            );
        }
        issues
    }

    /// The analyzer of one file against the current codebase, with the references the before-analysis hooks
    /// contributed, outside the full analysis's passes.
    fn file_analyzer<'ctx, 'ast, 'arena>(
        &'ctx self,
        arena: &'arena LocalArena,
        file: &'ctx File,
        resolved_names: &'ast ResolvedNames<'arena>,
        session: Option<&'ctx ExternalAnalysisSession>,
    ) -> Analyzer<'ctx, 'ast, 'arena> {
        let mut analyzer =
            Analyzer::new(arena, file, resolved_names, &self.codebase, &self.plugin_registry, self.settings.clone());
        if let Some(session) = session {
            analyzer = analyzer.with_external_analysis_session(session);
        }
        if !self.external_symbol_references.is_empty() {
            analyzer = analyzer.with_additional_symbol_references(&self.external_symbol_references);
        }

        analyzer
    }

    /// The files that declare one of `symbols` or whose code or declarations reference one, as the last analysis
    /// recorded it: the file of each declaration that is one or whose signature, body or attributes reference one, and
    /// each file whose top-level code does.
    fn files_naming(&self, symbols: &HashSet<(mago_word::Word, mago_word::Word)>) -> HashSet<FileId> {
        let mut declared_in: HashMap<mago_word::Word, Vec<FileId>> = HashMap::default();
        for (file_id, signature) in &self.codebase.file_signatures {
            for node in &signature.ast_nodes {
                declared_in.entry(node.name).or_default().push(*file_id);
            }
        }
        symbols
            .iter()
            .flat_map(|symbol| self.native_symbol_references.referrers_of(symbol))
            .chain(symbols.iter().map(|symbol| ReferenceOrigin::Symbol(*symbol)))
            .flat_map(|origin| match origin {
                ReferenceOrigin::File(name) => vec![FileId::new(name.as_bytes())],
                ReferenceOrigin::Symbol((symbol, member)) => {
                    declared_in.get(if symbol.is_empty() { &member } else { &symbol }).cloned().unwrap_or_default()
                }
            })
            .collect()
    }

    /// The `unchanged` files whose names are not in `invalid_files`: no read of theirs answers apart, and none of
    /// their references names a symbol or member whose populated signature changed.
    fn files_to_skip(&self, unchanged: &[FileId], invalid_files: &WordSet) -> HashSet<FileId> {
        unchanged
            .iter()
            .copied()
            .filter(|file_id| {
                self.database
                    .get(file_id)
                    .is_ok_and(|file| !invalid_files.contains(&mago_word::word(file.name.as_ref())))
            })
            .collect()
    }

    /// Runs the analyzer on host files, and on each package's `.sharp` file for its effect summaries alone.
    ///
    /// Returns `(aggregated_result, per_file_issues)` where `per_file_issues` contains
    /// only the files that were actually analyzed (not skipped).
    fn run_analyzer_selective(
        &self,
        codebase: &mut CodebaseMetadata,
        current_symbol_references: SymbolReferences,
        settings: &Settings,
        skip_files: &HashSet<FileId>,
        keep_lowering_inputs: bool,
    ) -> Result<SelectiveAnalysisOutput, OrchestratorError> {
        #[cfg(not(target_arch = "wasm32"))]
        const ANALYSIS_DURATION_THRESHOLD: Duration = Duration::from_secs(5);

        let analysis = Phase::start("analysis");
        let plugin_registry = &self.plugin_registry;
        #[cfg(not(target_arch = "wasm32"))]
        let trace_enabled = tracing::enabled!(tracing::Level::TRACE);
        #[cfg(not(target_arch = "wasm32"))]
        let snapshot_ns = AtomicU64::new(0);
        #[cfg(not(target_arch = "wasm32"))]
        let snapshot_count = AtomicU64::new(0);
        let external_session =
            self.plugin_registry.has_external_analyzer().then(|| self.external_session()).map(Arc::new);
        plugin_registry.prepare_external_analyzer().map_err(mago_analyzer::error::AnalysisError::from)?;
        let after_file = !self.scan_only
            && plugin_registry
                .has_external_after_file_analysis_hooks()
                .map_err(mago_analyzer::error::AnalysisError::from)?;
        let after_analysis = !self.scan_only
            && plugin_registry
                .has_external_after_analysis_hooks()
                .map_err(mago_analyzer::error::AnalysisError::from)?;
        let node_analysis_requirements =
            plugin_registry.external_node_analysis_requirements().map_err(mago_analyzer::error::AnalysisError::from)?;
        let declaring_files = self
            .database
            .files()
            .filter(|file| file.file_type == FileType::Host && !skip_files.contains(&file.id))
            .collect::<Vec<_>>();
        resolve_body_returns(
            codebase,
            &declaring_files,
            plugin_registry,
            settings,
            self.parser_settings,
            &self.namespace_classes,
            &self.changing_members,
            &self.extern_namespaces,
            external_session.as_deref(),
        )?;
        #[cfg(not(target_arch = "wasm32"))]
        let before_start = trace_enabled.then(Instant::now);
        let before = plugin_registry
            .run_external_before_analysis_hooks(codebase, external_session.as_deref())
            .map_err(mago_analyzer::error::AnalysisError::from)?;
        // A host reports only on the project's own files: those under the configuration's `paths`, and each other
        // `.sharp` file a compile checks as a file of the project, but never a Composer package's, which only the
        // checker's own errors refuse.
        let in_project = |issue: &Issue| {
            issue.primary_span().is_none_or(|span| {
                !self.package_files.contains(&span.file_id)
                    && self.database.get_ref(&span.file_id).is_ok_and(|file| file.file_type == FileType::Host)
            })
        };
        let references_changed = before.references != *self.external_symbol_references;
        let external_symbol_references = before.references;
        let effective_skip_files = if references_changed { HashSet::default() } else { skip_files.clone() };
        if external_session.is_some() {
            let project_files = self.database.files().filter(|file| file.file_type == FileType::Host);
            let (held, to_analyze) = project_files.fold((0, 0), |(held, to_analyze), file| {
                (held + 1, to_analyze + usize::from(!effective_skip_files.contains(&file.id)))
            });
            tracing::debug!("Analyzed {to_analyze} of {held} files with the extension hosts.");
        }
        // Changed references analyze every file again, the ones the pass meant to skip too, so no class stays safe.
        if references_changed {
            codebase.safe_symbols.clear();
            codebase.safe_symbol_members.clear();
        }
        // The effects solve reads the body of every PHP# file `mago compile` checks, a package's `.sharp` files among
        // them, so a call into a package has the effects of what it runs, spec section 29. Such a file is only
        // summarized: its issues, its uses and the hooks' view of it stay out of the project's analysis.
        let summarized_files: HashSet<FileId> = self
            .database
            .files()
            .filter(|file| file.file_type == FileType::Vendored && Dialect::of(file).is_sharp())
            .map(|file| file.id)
            .collect();
        let host_files: Vec<_> = self
            .database
            .files()
            .filter(|file| {
                (file.file_type == FileType::Host || summarized_files.contains(&file.id))
                    && !effective_skip_files.contains(&file.id)
            })
            .map(|file| self.database.get(&file.id))
            .collect::<Result<Vec<_>, _>>()?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(start) = before_start {
            tracing::trace!(
                issues = before.issues.len(),
                contributed_references = external_symbol_references.count_body_references()
                    + external_symbol_references.count_signature_references(),
                references_changed,
                elapsed = ?start.elapsed(),
                "Incremental external before-analysis hooks completed."
            );
        }

        if host_files.is_empty() && effective_skip_files.is_empty() {
            tracing::warn!("No host files found for analysis.");
        }
        let settings = settings.clone();
        let parser_settings = self.parser_settings;
        let namespace_classes = &self.namespace_classes;
        let changing_members = &self.changing_members;
        let extern_namespaces = &self.extern_namespaces;
        let analyzing_bar = (self.use_progress_bars && !self.scan_only && !host_files.is_empty())
            .then(|| create_progress_bar(host_files.len(), "🔬 Analyzing", ProgressBarTheme::Green));
        #[cfg(not(target_arch = "wasm32"))]
        let hang_watcher = trace_enabled.then(|| HangWatcher::spawn(rayon::current_num_threads()));
        #[cfg(not(target_arch = "wasm32"))]
        let slowest_files = trace_enabled.then(SlowestFiles::new);

        let results = host_files
            .into_par_iter()
            .map_init(LocalArena::new, |arena, source_file| {
                #[cfg(not(target_arch = "wasm32"))]
                let _hang_guard = hang_watcher.as_ref().map(|watcher| watcher.track(Arc::clone(&source_file)));
                #[cfg(not(target_arch = "wasm32"))]
                let file_start = trace_enabled.then(Instant::now);
                let file_id = source_file.id;
                let mut analysis_result = AnalysisResult::new(SymbolReferences::new());

                let program = parse_file_with_settings(arena, &source_file, parser_settings);
                // A parse error is an error in every mode, so a scan, which analyzes no file, still reports it.
                let parse_issues: IssueCollection = program.errors.iter().map(Issue::from).collect();
                if self.scan_only {
                    analysis_result.issues.extend(parse_issues.iter().cloned());
                    arena.reset();

                    return Ok((
                        file_id,
                        analysis_result,
                        parse_issues,
                        None,
                        Vec::new(),
                        HashSet::default(),
                        None,
                        None,
                    ));
                }
                let resolved_names = NameResolver::new(arena).resolve_in(
                    program,
                    namespace_classes,
                    changing_members,
                    extern_namespaces,
                );

                let semantics_checker = SemanticsChecker::new(settings.version);
                let mut analyzer =
                    Analyzer::new(arena, &source_file, &resolved_names, codebase, plugin_registry, settings.clone());
                if let Some(requirements) = node_analysis_requirements.as_ref() {
                    analyzer = analyzer.with_node_analysis_requirements(requirements);
                }
                if let Some(session) = external_session.as_deref() {
                    analyzer = analyzer.with_external_analysis_session(session);
                }
                if !external_symbol_references.is_empty() {
                    analyzer = analyzer.with_additional_symbol_references(&external_symbol_references);
                }
                if summarized_files.contains(&file_id) {
                    let mut artifacts = analyzer.analyze_with_artifacts(program, &mut analysis_result)?;
                    let mut errors = AnalysisResult::new(SymbolReferences::new());
                    errors.issues = parse_issues
                        .iter()
                        .cloned()
                        .chain(analysis_result.issues)
                        .filter(|issue| issue.level == Level::Error)
                        .collect();
                    arena.reset();
                    if let Some(analyzing_bar) = &analyzing_bar {
                        analyzing_bar.inc(1);
                    }

                    return Ok((
                        file_id,
                        errors,
                        parse_issues,
                        None,
                        std::mem::take(&mut artifacts.effect_summaries),
                        HashSet::default(),
                        None,
                        None,
                    ));
                }

                let semantic_issues = semantics_checker.check(&source_file, program, &resolved_names);
                let is_sharp = program.dialect.is_sharp();
                let mut artifacts = if is_sharp {
                    let artifacts = analyzer.analyze_with_artifacts(program, &mut analysis_result)?;
                    let analyzer_issues = std::mem::take(&mut analysis_result.issues);
                    let analyzer_issues =
                        drop_follow_on_issues(&source_file, program.errors, &semantic_issues, analyzer_issues);
                    analysis_result.issues.extend(parse_issues.iter().cloned());
                    analysis_result.issues.extend(semantic_issues);
                    analysis_result.issues.extend(analyzer_issues);
                    artifacts
                } else {
                    analysis_result.issues.extend(parse_issues.iter().cloned());
                    analysis_result.issues.extend(semantic_issues);
                    analyzer.analyze_with_artifacts(program, &mut analysis_result)?
                };
                #[cfg(not(target_arch = "wasm32"))]
                let snapshot_start = (trace_enabled && (after_file || after_analysis)).then(Instant::now);
                let snapshot = if after_file || after_analysis {
                    Some(Arc::new(
                        FileAnalysisSnapshot::new(
                            &source_file,
                            program,
                            &resolved_names,
                            &artifacts,
                            codebase,
                            node_analysis_requirements.as_ref(),
                            self.node_analysis_files.as_ref().is_none_or(|files| files.contains(&file_id)),
                        )
                        .map_err(|error| {
                            OrchestratorError::General(format!("Failed to retain external analysis data: {error}"))
                        })?,
                    ))
                } else {
                    None
                };
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(start) = snapshot_start {
                    snapshot_ns.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
                    snapshot_count.fetch_add(1, Relaxed);
                }

                #[cfg(not(target_arch = "wasm32"))]
                if analysis_result.time_in_analysis > ANALYSIS_DURATION_THRESHOLD {
                    tracing::warn!(
                        "Analysis of source file '{}' took longer than {}s: {}s",
                        mago_bytes::BytesDisplay(&source_file.name),
                        ANALYSIS_DURATION_THRESHOLD.as_secs_f32(),
                        analysis_result.time_in_analysis.as_secs_f32()
                    );
                }

                #[cfg(not(target_arch = "wasm32"))]
                if let (Some(slowest_files), Some(start)) = (slowest_files.as_ref(), file_start) {
                    slowest_files.record(start.elapsed(), Arc::clone(&source_file));
                }

                arena.reset();
                if let Some(analyzing_bar) = &analyzing_bar {
                    analyzing_bar.inc(1);
                }

                let effect_summaries = std::mem::take(&mut artifacts.effect_summaries);
                let listings = std::mem::take(&mut artifacts.listings);
                // A kept lowering input holds the file's call targets until the compile releases it.
                let (call_targets, lowering_input) = if keep_lowering_inputs && is_sharp {
                    let reaches = reaches_extension(codebase, &analysis_result.symbol_references);
                    (None, Some((artifacts.into_lowering_input(), reaches)))
                } else {
                    (Some(compact(artifacts.into_call_targets())), None)
                };

                Ok((
                    file_id,
                    analysis_result,
                    parse_issues,
                    snapshot,
                    effect_summaries,
                    listings,
                    lowering_input,
                    call_targets,
                ))
            })
            .collect::<Result<Vec<_>, OrchestratorError>>()?;
        if let Some(analyzing_bar) = analyzing_bar {
            remove_progress_bar(&analyzing_bar);
        }

        #[cfg(not(target_arch = "wasm32"))]
        drop(hang_watcher);

        #[cfg(not(target_arch = "wasm32"))]
        if trace_enabled {
            if let Some(slowest_files) = slowest_files {
                slowest_files.emit_slowest(20, "the analysis phase");
            }
            analyzer_telemetry::dump_and_reset();
            tracing::trace!(
                analyzed_files = results.len(),
                retained_snapshots = snapshot_count.load(Relaxed),
                snapshot_worker_cpu = ?Duration::from_nanos(snapshot_ns.load(Relaxed)),
                "Incremental external lifecycle parallel-phase summary."
            );
        }

        let mut aggregated_result = AnalysisResult::new(current_symbol_references);
        aggregated_result.issues = before.issues.into_iter().filter(in_project).collect();
        let mut per_file_issues: HashMap<FileId, IssueCollection> = HashMap::default();
        let mut per_file_parse_issues: HashMap<FileId, IssueCollection> = HashMap::default();
        let mut snapshots = Vec::new();
        let mut per_file_effect_summaries: HashMap<FileId, Vec<EffectSummary>> = HashMap::default();
        // The sets each file's analysis read whole, which join what its extensions read from the codebase.
        let mut reads_by_file: HashMap<FileId, AnalysisReads> = HashMap::default();
        let mut lowering_inputs: HashMap<FileId, (LoweringInput, bool)> = HashMap::default();
        let mut per_file_package_errors: HashMap<FileId, IssueCollection> = HashMap::default();

        let mut per_file_call_targets: HashMap<FileId, CallTargets> = HashMap::default();
        let listing_session = std::cell::OnceCell::new();
        for (file_id, result, parse_issues, snapshot, effect_summaries, listings, lowering_input, call_targets) in
            results
        {
            per_file_effect_summaries.insert(file_id, effect_summaries);
            if summarized_files.contains(&file_id) {
                per_file_package_errors.insert(file_id, result.issues);
                continue;
            }
            if let Some(lowering_input) = lowering_input {
                lowering_inputs.insert(file_id, lowering_input);
            }
            aggregated_result.symbol_references.extend(result.symbol_references);
            per_file_issues.insert(file_id, result.issues);
            per_file_parse_issues.insert(file_id, parse_issues);
            if let Some(call_targets) = call_targets {
                per_file_call_targets.insert(file_id, call_targets);
            }
            if !listings.is_empty() {
                let session = external_session
                    .as_deref()
                    .unwrap_or_else(|| listing_session.get_or_init(|| self.external_session()));
                let listings =
                    listings.into_iter().map(|listing| (listing, listing.answer(codebase, session))).collect();
                reads_by_file.insert(file_id, AnalysisReads { listings, ..AnalysisReads::default() });
            }
            snapshots.extend(snapshot);
        }

        let mut late_symbol_references_by_file = HashMap::<FileId, SymbolReferences>::default();

        if after_file {
            #[cfg(not(target_arch = "wasm32"))]
            let after_file_start = trace_enabled.then(Instant::now);
            let batches = snapshots
                .par_chunks(AFTER_FILE_ANALYSIS_BATCH_SIZE)
                .map(|files| {
                    plugin_registry.run_external_after_file_analysis_batch_hooks(
                        files,
                        codebase,
                        external_session.as_deref(),
                    )
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(mago_analyzer::error::AnalysisError::from)?;
            #[cfg(not(target_arch = "wasm32"))]
            let issue_count =
                batches.iter().flat_map(|batch| batch.issues_by_file.values()).map(IssueCollection::len).sum::<usize>();
            // A hook's issue stays with the file whose hooks reported it, wherever it points, so a pass that skips that
            // file keeps it, and the next run of its hooks replaces it.
            for batch in batches {
                for (file_id, issues) in batch.issues_by_file {
                    per_file_issues.entry(file_id).or_default().extend(issues.into_iter().filter(in_project));
                }
                for (file_id, references) in batch.references_by_file {
                    late_symbol_references_by_file.entry(file_id).or_default().extend(references);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(start) = after_file_start {
                tracing::trace!(
                    files = snapshots.len(),
                    batches = snapshots.len().div_ceil(AFTER_FILE_ANALYSIS_BATCH_SIZE),
                    issues = issue_count,
                    elapsed = ?start.elapsed(),
                    "Incremental external after-file hook batches completed."
                );
            }
        }

        let mut late_symbol_references = SymbolReferences::new();
        for file_id in &effective_skip_files {
            if let Some(state) = self.file_states.get(file_id) {
                late_symbol_references.extend(state.late_symbol_references.clone());
            }
        }
        for references in late_symbol_references_by_file.values() {
            late_symbol_references.extend(references.clone());
        }

        let mut native_symbol_references = std::mem::take(&mut aggregated_result.symbol_references);
        let references =
            SymbolReferenceParts::new(&native_symbol_references, &external_symbol_references, &late_symbol_references);

        let codebase_issues = if self.scan_only { IssueCollection::default() } else { codebase.take_issues(true) };

        if after_analysis {
            let analyzed = snapshots.iter().map(|snapshot| snapshot.file_id()).collect::<HashSet<_>>();
            let current = self
                .database
                .files()
                .filter(|file| file.file_type == FileType::Host)
                .map(|file| file.id)
                .collect::<HashSet<_>>();
            let mut project_files = self
                .analysis_snapshots
                .iter()
                .filter(|(file_id, _)| current.contains(file_id) && !analyzed.contains(file_id))
                .map(|(_, snapshot)| Arc::clone(snapshot))
                .collect::<Vec<_>>();
            project_files.extend(snapshots.iter().cloned());
            project_files.sort_unstable_by_key(|snapshot| snapshot.file_id());

            let late_reconciler = (!late_symbol_references.is_empty())
                .then(|| LateSymbolReferenceIssueReconciler::new(codebase, references));
            let mut project_result = AnalysisResult::new(std::mem::take(&mut native_symbol_references));
            project_result.issues.extend(aggregated_result.issues.iter().cloned());
            for issues in per_file_issues.values().cloned() {
                project_result.issues.extend(match late_reconciler.as_ref() {
                    Some(reconciler) => reconciler.reconcile(issues),
                    None => issues,
                });
            }
            for (file_id, state) in &self.file_states {
                if effective_skip_files.contains(file_id) {
                    let issues = state.unreconciled_analysis_issues.clone();
                    project_result.issues.extend(match late_reconciler.as_ref() {
                        Some(reconciler) => reconciler.reconcile(issues),
                        None => issues,
                    });
                    project_result.issues.extend(state.codebase_issues.iter().cloned());
                }
            }
            project_result.issues.extend(codebase_issues.iter().cloned());

            #[cfg(not(target_arch = "wasm32"))]
            let after_start = trace_enabled.then(Instant::now);
            let after_issues = plugin_registry
                .run_external_after_analysis_hooks(
                    &project_result,
                    &external_symbol_references,
                    &late_symbol_references,
                    &project_files,
                    codebase,
                    external_session.as_deref(),
                )
                .map_err(mago_analyzer::error::AnalysisError::from)?;
            native_symbol_references = project_result.symbol_references;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(start) = after_start {
                tracing::trace!(
                    files = project_files.len(),
                    issues = after_issues.len(),
                    elapsed = ?start.elapsed(),
                    "Incremental external after-analysis hooks completed."
                );
            }
            aggregated_result.issues.extend(after_issues.into_iter().filter(in_project));
        }

        if !self.scan_only {
            let reduced = plugin_registry
                .run_external_worker_reducers(external_session.as_deref())
                .map_err(mago_analyzer::error::AnalysisError::from)?;
            aggregated_result.issues.extend(reduced.into_iter().filter(in_project));
        }

        if !after_analysis {
            snapshots.clear();
        }

        // The safe marks tell this pass which code its skipped files' cached results stand for. An analysis of one file
        // after it, as the compile step runs, analyzes and types the whole file.
        codebase.safe_symbols.clear();
        codebase.safe_symbol_members.clear();

        let SessionReads { files, before_analysis: pass_reads, class_logs } =
            external_session.map(|session| session.take_reads()).unwrap_or_default();
        for (file_id, reads) in files {
            reads_by_file.entry(file_id).or_default().extension = reads;
        }
        analysis.end();

        Ok(SelectiveAnalysisOutput {
            result: aggregated_result,
            native_symbol_references,
            external_symbol_references,
            late_symbol_references,
            late_symbol_references_by_file,
            reads_by_file,
            pass_reads,
            class_logs,
            per_file_issues,
            per_file_parse_issues,
            per_file_call_targets,
            snapshots,
            codebase_issues,
            per_file_effect_summaries,
            per_file_package_errors,
            lowering_inputs,
        })
    }
}

/// Whether the code an analysis recorded `references` of reaches a PHP# extension member, which the extensions of its
/// file's namespace give it with no import. A collection's member is the collection's own, which no extension of the
/// namespace replaces.
fn reaches_extension(codebase: &CodebaseMetadata, references: &SymbolReferences) -> bool {
    let mut reaches_extension = false;
    references.for_each_reference(|_, (class, member), _| {
        reaches_extension |= !member.is_empty()
            && codebase.get_method(class, member).is_some_and(|method| {
                (method.flags.is_extension_method() || method.flags.is_extension_property())
                    && !is_collection_member(class, method)
            });
    });

    reaches_extension
}

fn scanned_class_likes(new_file_scans: &[(FileId, CodebaseMetadata)]) -> WordSet {
    new_file_scans.iter().flat_map(|(_, metadata)| metadata.class_likes.keys().copied()).collect()
}

/// The file of each populated PHP# declaration in `codebase` whose bound names a type that population left missing and
/// that `declared`, the lowercase names of the class-likes a scan just declared, now holds: such a bound was refused,
/// spec section 11, and only a scan of its file reads the bound again. Only the declarations of the files of `states`
/// whose bounds name one of `declared` are read. The names compare in lowercase, since the type is missing from
/// `codebase`, which keys it as a plain PHP class-like.
fn files_with_a_refused_bound<'state>(
    codebase: &CodebaseMetadata,
    states: impl IntoIterator<Item = &'state Shared<FileState>>,
    declared: &WordSet,
) -> HashSet<FileId> {
    // A bound population refused for a missing type is the refused type, and a bound the checker refuses stays refused.
    let names_a_declared_type = |template: &GenericTemplate| {
        !template.bound_refused
            && template.constraint.types.iter().all(|atomic| matches!(atomic, TAtomic::Error))
            && written_bound_names(template).any(|name| declared.contains(&name))
    };
    let mut files = HashSet::default();
    for state in states.into_iter().filter(|state| state.named_in_bounds.iter().any(|name| declared.contains(name))) {
        let classes = state
            .entry_keys
            .class_like_names
            .iter()
            .filter_map(|name| codebase.class_likes.get(name))
            .filter(|class| class.flags.is_sharp() && class.flags.is_populated())
            .filter(|class| class.template_types.values().any(names_a_declared_type))
            .map(|class| class.span.file_id);
        let functions = state
            .entry_keys
            .function_like_keys
            .iter()
            .filter_map(|key| codebase.function_likes.get(key))
            .filter(|function| function.flags.is_sharp() && function.flags.is_populated())
            .filter(|function| function.template_types.values().any(names_a_declared_type))
            .map(|function| function.span.file_id);
        files.extend(classes.chain(functions));
    }

    files
}

/// Each class-like a written bound of `metadata`'s PHP# class-likes and function-likes names, in lowercase, once each.
fn named_in_bounds(metadata: &CodebaseMetadata) -> Vec<Word> {
    let classes = metadata.class_likes.values().filter(|class| class.flags.is_sharp());
    let functions = metadata.function_likes.values().filter(|function| function.flags.is_sharp());
    let mut named: Vec<Word> = classes
        .flat_map(|class| class.template_types.values())
        .chain(functions.flat_map(|function| function.template_types.values()))
        .flat_map(written_bound_names)
        .collect();
    named.sort_unstable();
    named.dedup();

    named
}

/// Each class-like `template`'s written bound names by a reference population left as written, in lowercase.
fn written_bound_names(template: &GenericTemplate) -> impl Iterator<Item = Word> + '_ {
    let nodes = template.written_bound.iter().flat_map(|bound| bound.type_union.get_all_child_nodes());

    nodes.filter_map(|node| match node {
        TypeRef::Atomic(TAtomic::Reference(TReference::Symbol { name, .. })) => {
            Some(mago_word::ascii_lowercase_word(name.as_bytes()))
        }
        _ => None,
    })
}

/// A file's scan: the file, the hash of its contents, the metadata it declares, what the codebase scan plan captures of
/// it, and each class-like of its namespace that would win over a default class-like it names.
type FileScan = (Arc<File>, [u8; 16], CodebaseMetadata, Option<CodebaseScanFile>, Vec<Word>);

/// The first scan of each file an analysis from scratch scanned, and the settings it scanned them with.
///
/// The next analysis from scratch takes a file's scan when it scans with the same settings and holds the same file: its
/// name, path, type, flags and contents, everything a scan reads. A first scan resolves names against no class-like of
/// another file, so each analysis still scans again, against its own files, each file that names a class-like of them
/// that wins over a default class-like, as a host's stub may declare. A scan depends on no extension host: a host's
/// codebase scan plan only captures what a scan found, and its refinements apply to the codebase after every file is
/// scanned. So an analysis with hosts takes the scans of one without them, and captures its plan from each.
#[derive(Default)]
pub struct Scans {
    settings: Option<ScanSettings>,
    files: HashMap<FileId, Scan>,
}

impl std::fmt::Debug for Scans {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Scans").field(&self.files.len()).finish()
    }
}

/// What a scan reads besides its file.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ScanSettings {
    parser: ParserSettings,
    php_version: PHPVersion,
    /// Whether the scan collects the class-likes the file reaches.
    reach: bool,
}

/// A file's first scan, and the file it scanned.
struct Scan {
    file: Arc<File>,
    metadata: CodebaseMetadata,
    namespace_classes: Vec<Word>,
    reached: WordSet,
}

/// Serves `scans`, round by round through `autoloader`, the files Composer loads up front and the plain PHP vendor file
/// of each class-like a scan reaches, as `reached` holds the first round's, that neither `prelude` nor a scan declares,
/// scanning them with `scan_files`, until no scan reaches another, as PHP's autoloader reads a class's file once the
/// code first names the class. A file `held` gives is the one another analysis of the run read, which it serves
/// instead of reading the file again. Returns the files it served, which `database` doesn't hold.
fn autoload(
    autoloader: &Autoloader,
    database: &ReadDatabase,
    prelude: &CodebaseMetadata,
    scans: &mut Vec<FileScan>,
    mut reached: Vec<WordSet>,
    held: impl Fn(FileId) -> Option<Arc<File>> + Sync,
    scan_files: impl Fn(Vec<Arc<File>>) -> Result<Vec<(FileScan, WordSet)>, ExternalAnalyzerError>,
) -> Result<Vec<Arc<File>>, OrchestratorError> {
    let mut declared = prelude.symbols.clone();
    for (_, _, metadata, _, _) in scans.iter() {
        declared.extend_ref(&metadata.symbols);
    }

    let mut tried = WordSet::default();
    let mut served_ids: HashSet<FileId> = HashSet::default();
    let mut served = Vec::new();
    let folders = CanonicalFolders::default();
    let mut read = autoloader.files(&folders, &held)?;
    loop {
        let names: Vec<Word> = reached
            .iter()
            .flatten()
            .filter(|name| {
                !declared.contains(declared.class_key(**name))
                    && tried.insert(mago_word::ascii_lowercase_word(name.as_bytes()))
            })
            .copied()
            .collect();
        read.extend(
            names
                .par_iter()
                .filter_map(|name| autoloader.load(name.as_bytes(), &folders, &held).transpose())
                .collect::<Result<Vec<_>, _>>()?,
        );
        let files: Vec<Arc<File>> = std::mem::take(&mut read)
            .into_iter()
            .filter(|file| database.get(&file.id).is_err() && served_ids.insert(file.id))
            .collect();
        if files.is_empty() {
            break;
        }

        let round: Vec<FileScan>;
        (round, reached) =
            scan_files(files.clone()).map_err(mago_analyzer::error::AnalysisError::from)?.into_iter().unzip();
        for (_, _, metadata, _, _) in &round {
            declared.extend_ref(&metadata.symbols);
        }
        scans.extend(round);
        served.extend(files);
    }
    scans.sort_unstable_by_key(|(file, ..)| file.id);
    tracing::debug!("Composer's autoload maps served {} vendor files.", served.len());

    Ok(served)
}

/// Scans `file` into the codebase metadata it declares, with its signature and the scan `plan` captures of it, its
/// names resolved against `namespace_classes` and `extern_namespaces`. Also returns each class-like of the file's
/// namespace that would win over a default class-like the file names, and with `reach` each name of a class-like the
/// file reaches: those its scan names, and for a host file or a `.sharp` file, whose code the analysis or the engine
/// reads, every name its code resolves and each class-like a `@var` tag of its bodies names.
#[allow(clippy::too_many_arguments)]
fn scan_file(
    arena: &LocalArena,
    file: &Arc<File>,
    parser_settings: ParserSettings,
    php_version: PHPVersion,
    plan: Option<&CodebaseScanPlan>,
    namespace_classes: &NamespaceClasses,
    extern_namespaces: &ExternNamespaces,
    reach: bool,
) -> Result<(CodebaseMetadata, Option<CodebaseScanFile>, Vec<Word>, WordSet), ExternalAnalyzerError> {
    let program = parse_file_with_settings(arena, file, parser_settings);
    if program.has_errors() {
        tracing::warn!(
            "Encountered {} parsing error(s) in '{}'. Codebase analysis may be incomplete.",
            program.errors.len(),
            mago_bytes::BytesDisplay(&file.name),
        );
    }

    // A scan reads no write of a local, so it needs no changing members.
    let resolved_names =
        NameResolver::new(arena).resolve_in(program, namespace_classes, &ChangingMembers::default(), extern_namespaces);
    let mut metadata = scan_program(arena, file, program, &resolved_names, php_version);
    metadata.set_file_signature(file.id, signature_builder::build_file_signature(program, &resolved_names));
    if file.file_type.is_patch() {
        metadata.convert_partial_to_patch();
    }
    let codebase_scan = plan.map(|plan| plan.capture(file, &metadata)).transpose()?.flatten();
    let mut reached = WordSet::default();
    if reach {
        reached = metadata.named_class_likes();
        if file.file_type == FileType::Host || program.dialect.is_sharp() {
            reached.extend(resolved_names.iter().map(|(_, _, name, _)| mago_word::word(name)));
            reached.extend(var_tag_class_likes(arena, program));
        }
    }

    Ok((metadata, codebase_scan, resolved_names.namespace_classes().map(mago_word::word).collect(), reached))
}

/// Each class-like `metadata` declares, by its name as written and whether it is PHP#, in order.
fn declared_in(metadata: &CodebaseMetadata) -> Vec<(Word, bool)> {
    let mut declared: Vec<(Word, bool)> = metadata
        .class_likes
        .values()
        .map(|class_like| (class_like.original_name, class_like.flags.is_sharp()))
        .collect();
    declared.sort_unstable();

    declared
}

/// Writes again the payload of each selected file whose attributes hold a PHP# member read, against the merged scan of
/// every file, which `merged_scan` builds only when one of them does: only the whole scan tells a class constant from a
/// namespace's constant or an enum's case object, spec section 23. Returns whether a payload changed.
pub(crate) fn resolve_member_reads<'files>(
    files: impl IntoIterator<Item = &'files mut CodebaseScanFile>,
    merged_scan: impl FnOnce() -> CodebaseMetadata,
) -> Result<bool, ExternalAnalyzerError> {
    let files: Vec<&mut CodebaseScanFile> = files.into_iter().collect();
    if !files.iter().any(|file| file.holds_member_reads()) {
        return Ok(false);
    }

    let scan = Arc::new(merged_scan());
    files.into_iter().try_fold(false, |changed, file| Ok(file.resolve_member_reads(&scan)? || changed))
}

/// The refinements of each file among `refinements`, in the order the codebase scan gave them.
fn by_file(refinements: &[DeclarationRefinement]) -> StableMap<FileId, Vec<DeclarationRefinement>> {
    let mut files: StableMap<FileId, Vec<DeclarationRefinement>> = StableMap::default();
    for refinement in refinements {
        files.entry(refinement.file_id()).or_default().push(refinement.clone());
    }

    files
}

/// The names of the extension members `metadata` declares that take their receiver by `ref`, spec section 26, and so
/// change it, as a `List`'s `add`.
pub(crate) fn receiver_changing_members(metadata: &CodebaseMetadata) -> impl Iterator<Item = Word> + '_ {
    metadata
        .function_likes
        .values()
        .filter(|member| {
            member.flags.is_extension_method()
                && member.parameters.first().is_some_and(|receiver| receiver.flags.is_by_reference())
        })
        .map(|member| member.original_name)
}

/// The symbol `declaration` declares in `codebase`, as the reference graph keys it: a function by its name, and a class
/// or a member by the class and the member.
fn extern_symbol(
    codebase: &CodebaseMetadata,
    declaration: &ExternMetadata,
) -> Option<(mago_word::Word, mago_word::Word)> {
    codebase.extern_declaration(declaration).map(reference_symbol)
}

/// The symbol a key of [`CodebaseMetadata::function_likes`] names, as the reference graph keys it: a function by its
/// name, and a method by its class and its name.
fn reference_symbol((class, member): (mago_word::Word, mago_word::Word)) -> (mago_word::Word, mago_word::Word) {
    if class.is_empty() { (member, mago_word::empty_word()) } else { (class, member) }
}

/// The `extern` declarations in `file_id`, in the codebase's order. A body's summary records the effects of the
/// declarations its calls fall under, and the second declaration of a target is an error in its own file, so a change
/// to them changes files that the signature diff cannot see.
fn externs_in(codebase: &CodebaseMetadata, file_id: FileId) -> Vec<&ExternMetadata> {
    let mut externs: Vec<&ExternMetadata> =
        codebase.externs.values().flatten().filter(|declaration| declaration.span.file_id == file_id).collect();
    externs.sort();
    externs
}

/// The extension members `file_id` declares, spec section 26, each with its method and its receiver's type as written,
/// in the codebase's order. A file's call reaches the member that fits its receiver among those in its scope, and a
/// member of its namespace applies with no import, so a change to them changes files that the signature diff cannot
/// see.
fn extensions_in(codebase: &CodebaseMetadata, file_id: FileId) -> Vec<(Word, MethodIdentifier, Option<Word>)> {
    let mut extensions: Vec<(Word, MethodIdentifier, Option<Word>)> = codebase
        .extensions
        .iter()
        .flat_map(|(name, members)| {
            members.iter().filter(|(span, _)| span.file_id == file_id).map(|(_, method)| {
                let receiver = codebase
                    .get_method_by_id(method)
                    .and_then(|metadata| metadata.parameters.first())
                    .and_then(|receiver| receiver.get_type_declaration_metadata())
                    .map(|receiver| receiver.type_union.get_id());

                (*name, *method, receiver)
            })
        })
        .collect();
    extensions.sort_by_key(|(name, method, _)| (*name, *method));
    extensions
}

/// What the last analysis's before-analysis hooks read from the codebase, which every file counts as its own: they
/// run once, before any file, so what they read may decide any file's results. A file's own hooks answer it only from
/// what they read for it, which its state keeps.
fn pass_reads(pass: &ExtensionReads) -> FileReads {
    let mut reads = pass.code.clone();
    reads.extend(pass.issues.clone());

    reads
}

/// Every read the extension hooks, issue filters and providers made in the last analysis, the pass's and each file's
/// together.
fn extension_reads(file_states: &HashMap<FileId, Shared<FileState>>, pass: &ExtensionReads) -> FileReads {
    let mut reads = code_reads(file_states, pass);
    reads.extend(pass.issues.clone());
    for state in file_states.values() {
        reads.extend(state.reads.extension.issues.clone());
    }

    reads
}

/// Every read the plugins that register a provider made in the last analysis, in any callback, the pass's and each
/// file's together, which can change the analyzed code.
fn code_reads(file_states: &HashMap<FileId, Shared<FileState>>, pass: &ExtensionReads) -> FileReads {
    let mut reads = pass.code.clone();
    for state in file_states.values() {
        reads.extend(state.reads.extension.code.clone());
    }

    reads
}

/// The key `codebase` holds `member`, a member of `class`'s signature node, under: a method's by `class`'s rule, which
/// only population knows, as a plain class with exact names keys `syncedId`, spec section 24, and any other member's by
/// its name. A signature names a method as declared, so the key of each change and each reference meets.
fn member_key(codebase: &CodebaseMetadata, class: Word, member: &DefSignatureNode) -> Word {
    if member.is_function { codebase.method_key(class, member.name) } else { member.name }
}

/// Whether `codebase` keeps a built-in under the name of `node`, a top-level signature node, so the node is a library's
/// polyfill of a name the engine builds in, as `if (!function_exists('str_starts_with'))` declares. The built-in keeps
/// the name (`should_replace_metadata`), so the node declares nothing any code reads.
fn is_kept_built_in(codebase: &CodebaseMetadata, node: &DefSignatureNode) -> bool {
    let name = node.name;
    if node.is_function {
        codebase.get_function(name).is_some_and(|function| function.flags.is_built_in())
    } else {
        codebase.get_class_like(name).is_some_and(|class_like| class_like.flags.is_built_in())
            || codebase.get_constant(name).is_some_and(|constant| constant.flags.is_built_in())
    }
}

/// Keeps the keys whose entry in the merged codebase `file_id` declared.
///
/// This is [`CodebaseMetadata::extract_owned_keys`] applied after the merge, so a file's scan
/// need not outlive it: an entry's span names the file that declared it, and one file declares
/// at most one entry per name.
fn retain_owned_keys(
    keys: &mut CodebaseEntryKeys,
    file_id: FileId,
    merged: &CodebaseMetadata,
    merged_aliases: &HashSet<(Word, FileId)>,
) {
    keys.class_like_names
        .retain(|name| merged.class_likes.get(name).is_some_and(|entry| entry.span.file_id == file_id));
    keys.class_like_aliases.retain(|(alias, _, _)| merged_aliases.contains(&(*alias, file_id)));
    keys.function_like_keys
        .retain(|key| merged.function_likes.get(key).is_some_and(|entry| entry.span.file_id == file_id));
    keys.constant_names.retain(|name| merged.constants.get(name).is_some_and(|entry| entry.span.file_id == file_id));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::similar_names)]
mod tests {
    use super::*;

    use std::borrow::Cow;
    use std::path::Path;
    use std::sync::LazyLock;

    use mago_analyzer::plugin::PluginRegistry;
    use mago_database::Database;
    use mago_database::DatabaseConfiguration;
    use mago_database::file::File;
    use mago_word::word;

    static PLUGIN_REGISTRY: LazyLock<Arc<PluginRegistry>> =
        LazyLock::new(|| Arc::new(PluginRegistry::with_library_providers()));

    fn make_database(files: Vec<(&str, &str)>) -> Database<'static> {
        let config = DatabaseConfiguration {
            workspace: Cow::Owned(Path::new("/test").to_path_buf()),
            paths: vec![Cow::Borrowed(b"src")],
            includes: vec![],
            patches: vec![],
            excludes: vec![],
            extensions: vec![Cow::Borrowed(b"php")],
            glob: mago_database::GlobSettings::default(),
        };

        let mut db = Database::new(config);
        for (name, contents) in files {
            db.add(File::new(
                Cow::Owned(name.as_bytes().to_vec()),
                FileType::Host,
                None,
                Cow::Owned(contents.as_bytes().to_vec()),
            ));
        }

        db
    }

    fn make_service(db: &Database<'_>) -> IncrementalAnalysisService {
        IncrementalAnalysisService::new(
            db.read_only(),
            Default::default,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        )
    }

    fn make_prelude_service(db: &Database<'_>) -> IncrementalAnalysisService {
        IncrementalAnalysisService::new(
            db.read_only(),
            prelude,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        )
    }

    static PRELUDE_DECODES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn counted_prelude() -> (CodebaseMetadata, SymbolReferences) {
        PRELUDE_DECODES.fetch_add(1, Relaxed);
        let file = File::new(
            Cow::Borrowed(b"prelude.php"),
            FileType::Builtin,
            None,
            Cow::Borrowed(b"<?php\nfunction from_prelude(): int { return 1; }\n"),
        );
        let arena = LocalArena::new();
        let program = parse_file_with_settings(&arena, &file, ParserSettings::default());
        let resolved_names = NameResolver::new(&arena).resolve(program);
        let mut codebase = scan_program(&arena, &file, program, &resolved_names, Settings::default().version);
        let mut symbol_references = SymbolReferences::new();
        populate_codebase(&mut codebase, &mut symbol_references, WordSet::default(), HashSet::default());

        (codebase, symbol_references)
    }

    #[test]
    fn the_prelude_is_decoded_for_each_analysis_from_scratch_and_never_kept() {
        let db = make_database(vec![("src/main.php", "<?php\nfunction main(): int { return from_prelude(); }\n")]);
        let mut service = IncrementalAnalysisService::new(
            db.read_only(),
            counted_prelude,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        );
        assert_eq!(PRELUDE_DECODES.load(Relaxed), 0);

        let first = service.analyze().expect("Full analysis failed.");
        assert!(first.issues.is_empty(), "{:#?}", first.issues);
        assert_eq!(PRELUDE_DECODES.load(Relaxed), 1);

        service.reset();
        let again = service.analyze().expect("Full analysis after a reset failed.");
        assert!(again.issues.is_empty(), "{:#?}", again.issues);
        assert_eq!(PRELUDE_DECODES.load(Relaxed), 2);
    }

    fn diff_issues(a: &IssueCollection, b: &IssueCollection) -> (Vec<String>, Vec<String>) {
        let sig = |i: &Issue| -> String {
            let span_info = i
                .annotations
                .iter()
                .find(|ann| ann.kind == mago_reporting::AnnotationKind::Primary)
                .map(|ann| format!("{:?}:{:?}", ann.span.file_id, ann.span.start))
                .unwrap_or_default();
            format!("{}:{}:{}", i.code.as_deref().unwrap_or("?"), span_info, i.message)
        };

        let sigs_a: HashSet<String> = a.iter().map(sig).collect();
        let sigs_b: HashSet<String> = b.iter().map(sig).collect();

        let only_a: Vec<_> = sigs_a.difference(&sigs_b).cloned().collect();
        let only_b: Vec<_> = sigs_b.difference(&sigs_a).cloned().collect();

        (only_a, only_b)
    }

    /// The interop matrix's reference cells, spec section 24: plain PHP calls the twin `Total` of a PHP# class, and the
    /// method a plain class takes from a PHP# interface's `Defaults` trait, by its name and by an alias. The references
    /// the analysis records, which the SDK's `getReferencesTo()` and `getReferencesFrom()` read, name each method the
    /// call reaches by its exact name, and never its twin.
    #[test]
    fn the_references_of_a_plain_call_name_the_php_sharp_method_it_reaches_exactly() {
        let db = make_database(vec![
            (
                "src/Interop/Ledger.sharp",
                "namespace Interop;\n\npublic class Ledger\n{\n    public virtual int total() => 3;\n\n    public virtual int Total() => 4;\n}\n",
            ),
            (
                "src/Interop/Recording.sharp",
                "namespace Interop;\n\npublic interface Recording\n{\n    int recordEntry() => 2;\n}\n",
            ),
            (
                "src/Demo/Matrix.php",
                "<?php\n\nnamespace Demo;\n\nclass Inherits extends \\Interop\\Ledger {}\n\nclass TakesDefaults implements \\Interop\\Recording { use \\Interop\\Recording\\Defaults; }\n\nclass Aliases implements \\Interop\\Recording { use \\Interop\\Recording\\Defaults { recordEntry as entry; } }\n\nfunction upper(Inherits $o): int { return $o->Total(); }\n\nfunction taken(TakesDefaults $o): int { return $o->recordEntry(); }\n\nfunction aliased(Aliases $o): int { return $o->entry(); }\n",
            ),
        ]);
        let mut service = make_service(&db);
        service.analyze().expect("the matrix analyzes");
        let referencing = |class: &[u8], method: &[u8]| {
            service.symbol_references().count_referencing_symbols(&(word(class), word(method)), false)
        };

        assert_eq!(
            [
                referencing(b"Interop\\Ledger", b"Total"),
                referencing(b"Interop\\Ledger", b"total"),
                referencing(b"Interop\\Recording\\Defaults", b"recordEntry"),
                referencing(b"Interop\\Recording\\Defaults", b"recordentry"),
            ],
            [1, 0, 2, 0]
        );
    }

    #[test]
    fn test_initial_analysis_runs_successfully() {
        let db = make_database(vec![(
            "src/main.php",
            "<?php\nfunction greet(string $name): string { return 'Hello ' . $name; }\n",
        )]);

        let mut service = make_service(&db);
        service.analyze().expect(
            "Initial analysis failed when it should have succeeded. Check that the parser and analyzer can handle basic PHP code."
        );
        assert!(service.is_initialized());
    }

    #[test]
    fn issues_come_out_in_file_order() {
        let files = (0..24)
            .map(|index| {
                (format!("src/file{index}.php"), format!("<?php\nfunction f{index}(): int {{ return 'text'; }}\n"))
            })
            .collect::<Vec<_>>();
        let db = make_database(files.iter().map(|(name, contents)| (name.as_str(), contents.as_str())).collect());

        let issues = make_service(&db).analyze().expect("Full analysis failed.").issues;
        let reported = issues
            .iter()
            .filter_map(|issue| issue.annotations.iter().find(|annotation| annotation.kind.is_primary()))
            .map(|annotation| annotation.span.file_id)
            .collect::<Vec<_>>();

        let mut ordered = reported.clone();
        ordered.sort();
        assert_eq!(reported.len(), files.len(), "{issues:#?}");
        assert_eq!(reported, ordered);
    }

    #[test]
    fn a_name_declared_in_two_files_survives_signature_edits_to_either_file() {
        let declarations = |value: &str, kind: &str| {
            format!(
                "<?php\nclass Shared {{ public function value(): {kind} {{ return {value}; }} }}\nclass_alias(Shared::class, 'Alias');\nfunction shared(): {kind} {{ return {value}; }}\nconst SHARED = {value};\n"
            )
        };
        let user = "<?php\nfunction user(): int { return (new Shared())->value() + (new Alias())->value() + shared() + SHARED; }\n";
        let first = declarations("1", "int");
        let second = declarations("2", "int");
        let mut db = make_database(vec![
            ("src/first.php", first.as_str()),
            ("src/second.php", second.as_str()),
            ("src/user.php", user),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        for (name, contents) in [
            ("src/second.php", declarations("'2'", "string")),
            ("src/second.php", second),
            ("src/first.php", declarations("'1'", "string")),
            ("src/first.php", first),
        ] {
            db.update(FileId::new(name.as_bytes()), Cow::Owned(contents.into_bytes()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");
            assert_matches_full(&service, &db, name);
        }
    }

    #[test]
    fn test_incremental_no_change_returns_same_result() {
        let db = make_database(vec![
            ("src/a.php", "<?php\nfunction foo(): int { return 42; }\n"),
            ("src/b.php", "<?php\nfunction bar(): string { return 'hello'; }\n"),
        ]);

        let mut service = make_service(&db);
        let initial = service.analyze().expect("Full analysis failed.");

        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        assert_eq!(initial.issues.len(), incremental.issues.len());
    }

    #[test]
    fn test_incremental_after_body_change_matches_full() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction get_value(): int { return 42; }\n"),
            ("src/b.php", "<?php\nfunction use_value(): int { return get_value(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction get_value(): int { return 99; }\n".to_vec()));

        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Incremental and full analysis produced different issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    /// A service restored from the state another persisted after its analysis takes up where that one left off: after
    /// a body edit it analyzes the edited file alone, after a signature edit the file that reads the edited declaration
    /// too, and each time it reports what a full analysis of the edited tree reports.
    #[test]
    fn a_restored_service_rechecks_only_what_changed_and_matches_a_full_analysis() {
        let files = vec![
            ("src/a.php", "<?php\nfunction get_value(): int { return 42; }\n"),
            ("src/b.php", "<?php\nfunction use_value(): int { return get_value(); }\n"),
            ("src/c.php", "<?php\nfunction other(): string { return 'c'; }\n"),
        ];
        for (edit, analyzed) in [
            ("<?php\nfunction get_value(): int { return 99; }\n", vec!["src/a.php"]),
            ("<?php\nfunction get_value(): string { return 'x'; }\n", vec!["src/a.php", "src/b.php"]),
        ] {
            let mut db = make_database(files.clone());
            let mut first = make_service(&db);
            first.analyze().expect("the first analysis runs");
            let store = tempfile::tempdir().unwrap();
            let objects = Objects::at(store.path());
            let root =
                first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");

            db.update(FileId::new(b"src/a.php"), Cow::Owned(edit.as_bytes().to_vec()));
            let mut restored = make_service(&db);
            assert!(
                restored
                    .restore(&objects, root, b"key", None, &CanonicalFolders::default())
                    .expect("the state restores"),
                "{edit}"
            );
            let incremental = restored.analyze_incremental(None).expect("the recheck runs");
            let full = make_service(&db).analyze().expect("the full analysis runs");

            let expected: HashSet<FileId> = analyzed.iter().map(|name| FileId::new(name.as_bytes())).collect();
            assert_eq!(restored.analyzed_files, expected, "{edit}");
            let (only_incremental, only_full) = diff_issues(&incremental.issues, &full.issues);
            assert!(only_incremental.is_empty() && only_full.is_empty(), "{edit}: {only_incremental:?} {only_full:?}");
        }
    }

    /// State stored under another key, or with an object cut short, restores nothing, and the service stays as it was,
    /// to analyze from scratch.
    #[test]
    fn state_under_another_key_or_cut_short_restores_nothing() {
        let db = make_database(vec![("src/a.php", "<?php\nfunction get_value(): int { return 42; }\n")]);
        let mut first = make_service(&db);
        first.analyze().expect("the first analysis runs");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");

        let mut restored = make_service(&db);

        assert!(
            !restored
                .restore(&objects, root, b"another", None, &CanonicalFolders::default())
                .expect("the restore runs")
        );
        let path = std::fs::read_dir(store.path().join("pack"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|extension| extension == "pack"))
            .expect("the store holds one pack");
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert!(
            !restored.restore(&objects, root, b"key", None, &CanonicalFolders::default()).expect("the restore runs")
        );
        assert!(!restored.is_initialized());
    }

    /// A service restored from the store after each edit, as each `mago compile` is, encodes again only the parts the
    /// edit changed: a method body edit's file, a signature edit's file and its caller's, a parent's edit and its
    /// child's, an added file's, and none for a deleted file. A package's PHP# file, which every run summarizes again,
    /// is never encoded again. The codebase restored from that store is the codebase restored from a store the service
    /// writes whole.
    #[test]
    fn a_stored_service_encodes_again_only_the_parts_an_edit_changed_and_restores_what_a_whole_store_gives() {
        let mut db = make_database(vec![
            ("src/parent.php", "<?php\nclass ParentThing { public function name(): string { return 'p'; } }\n"),
            ("src/child.php", "<?php\nclass ChildThing extends ParentThing {}\n"),
            ("src/a.php", "<?php\nclass Value { public function get(): int { return 42; } }\n"),
            ("src/b.php", "<?php\nclass User { public function read(Value $value): int { return $value->get(); } }\n"),
        ]);
        let package = "vendor/acme/tools/Tools/Writer.sharp";
        db.add(File::new(
            Cow::Borrowed(package.as_bytes()),
            FileType::Vendored,
            None,
            Cow::Borrowed(&b"namespace Tools;\n\npublic class Writer\n{\n    public int write() => 1;\n}\n"[..]),
        ));
        let mut first = make_service(&db);
        first.analyze().expect("the first analysis runs");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let mut root =
            first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
        let parent = "<?php\nclass ParentThing { public function name(): string { return 'p'; } public function size(): int { return 1; } }\n";
        let edits: [(&str, Option<&str>, &[&str]); 5] = [
            ("src/a.php", Some("<?php\nclass Value { public function get(): int { return 43; } }\n"), &["src/a.php"]),
            (
                "src/a.php",
                Some("<?php\nclass Value { public function get(): string { return 'x'; } }\n"),
                &["src/a.php", "src/b.php"],
            ),
            ("src/parent.php", Some(parent), &["src/parent.php", "src/child.php"]),
            (
                "src/new.php",
                Some("<?php\nclass Added { public function one(): int { return 1; } }\n"),
                &["src/new.php"],
            ),
            ("src/new.php", None, &[]),
        ];
        let mut encodings = Vec::new();
        for (name, edit, encoded) in edits {
            let file_id = FileId::new(name.as_bytes());
            match edit {
                Some(code) if db.get(&file_id).is_ok() => {
                    db.update(file_id, Cow::Owned(code.as_bytes().to_vec()));
                }
                Some(code) => {
                    db.add(File::new(
                        Cow::Owned(name.as_bytes().to_vec()),
                        FileType::Host,
                        None,
                        Cow::Owned(code.as_bytes().to_vec()),
                    ));
                }
                None => {
                    db.delete(file_id);
                }
            }
            let mut service = make_service(&db);
            assert!(
                service
                    .restore(&objects, root, b"key", None, &CanonicalFolders::default())
                    .expect("the state restores"),
                "{name}"
            );
            service.analyze_incremental(None).expect("the recheck runs");

            let reused = std::mem::take(service.stored.get_mut().unwrap());
            let reused_references = service.stored_references.get_mut().unwrap().take();
            let whole_store = tempfile::tempdir().unwrap();
            let whole_objects = Objects::at(whole_store.path());
            let whole = service.persist(b"key", 0, &whole_objects).expect("the whole state is stored").unwrap();
            *service.stored.get_mut().unwrap() = reused;
            *service.stored_references.get_mut().unwrap() = reused_references;
            root = service.persist(b"key", 0, &objects).expect("the state is stored").unwrap();

            let files = ["src/parent.php", "src/child.php", "src/a.php", "src/b.php", "src/new.php", package];
            let mut parts: Vec<&str> = files
                .into_iter()
                .filter(|file| service.encoded_parts.lock().unwrap().contains(&part_name(FileId::new(file.as_bytes()))))
                .collect();
            if service.encoded_parts.lock().unwrap().contains(SHARED) {
                parts.push("the shared part");
            }
            encodings.push((name, parts, encoded));
            let mut restored = make_service(&db);
            assert!(
                restored
                    .restore(&objects, root, b"key", None, &CanonicalFolders::default())
                    .expect("the state restores"),
                "{name}"
            );
            let mut from_whole = make_service(&db);
            assert!(
                from_whole
                    .restore(&whole_objects, whole, b"key", None, &CanonicalFolders::default())
                    .expect("the whole state restores"),
                "{name}"
            );
            assert!(restored.codebase == from_whole.codebase, "{name}: the restored codebases differ");
        }
        let (observed, expected): (Vec<_>, Vec<_>) =
            encodings.into_iter().map(|(name, parts, encoded)| ((name, parts), (name, encoded.to_vec()))).unzip();
        assert_eq!(observed, expected);
    }

    /// A class whose name the keys of two files hold, as a duplicate declaration's keys do, is stored in the part of the
    /// file that comes first among the stored files, whichever file that is, and only there, so restoring the parts
    /// gives back the one class the codebase holds.
    #[test]
    fn an_entry_two_files_declare_is_stored_in_the_first_file_s_part() {
        let db = make_database(vec![
            ("src/a.php", "<?php\nclass Twin { public function one(): int { return 1; } }\n"),
            ("src/b.php", "<?php\nclass Other { public function two(): int { return 2; } }\n"),
        ]);
        let mut service = make_service(&db);
        service.analyze().expect("the analysis runs");
        let twin = word("twin");
        let keys = |name: &str| service.file_states[&FileId::new(name.as_bytes())].entry_keys.clone();
        let declaring = keys("src/a.php");
        let mut duplicate = keys("src/b.php");
        duplicate.class_like_names.push(twin);

        for owners in [[&declaring, &duplicate], [&duplicate, &declaring]] {
            let entries = service.codebase.file_entries(&owners);
            let codebase_parts = service.codebase.parts(&owners);
            let parts: Vec<CodebaseMetadata> = (0..=2).map(|index| codebase_parts.part(index)).collect();

            let holding: Vec<bool> = parts.iter().map(|part| part.class_likes.contains_key(&twin)).collect();
            assert_eq!(holding, [true, false, false]);
            assert!(!parts[2].symbols.contains(twin));
            let held: Vec<CodebaseEntries> = parts.iter().map(CodebaseMetadata::shared_entries).collect();
            assert_eq!(entries.len(), held.len());
            assert!(entries.iter().zip(&held).all(|(given, held)| given.shares_entries_with(held)));
        }
    }

    #[test]
    fn a_stored_part_holds_each_of_its_words_once() {
        let db = make_database(vec![(
            "src/a.php",
            "<?php\nclass Value {\n    public function first(Value $value): Value { return $value; }\n    public function second(Value $value): Value { return $value; }\n}\n",
        )]);
        let mut service = make_service(&db);
        service.analyze().expect("the analysis runs");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = service.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
        let tree = objects.read_tree(root).expect("the tree reads");
        let (_, id) = tree.get(&part_name(FileId::new(b"src/a.php"))).expect("the tree holds the file's part");
        let stored = objects.read_blob(id).expect("the part reads");

        let (words, _) = bincode::serde::decode_from_slice::<Vec<Word>, _>(&stored, bincode::config::standard())
            .expect("the part's table decodes");

        assert_eq!(words.iter().filter(|word| word.as_bytes() == b"Value").count(), 1);
        assert_eq!(words.iter().collect::<HashSet<_>>().len(), words.len());
        decode_part::<PartBlob>(&stored).unwrap();
    }

    #[test]
    fn a_restored_blob_holds_each_of_its_words_once() {
        let db = make_database(vec![(
            "src/a.php",
            "<?php\nclass Value {\n    public function first(Value $value): Value { return $value; }\n    public function second(Value $value): Value { return $value->first($value); }\n}\nfunction make(Value $value): Value { return $value->second($value); }\n",
        )]);
        let mut service = make_service(&db);
        service.analyze().expect("the analysis runs");
        let registry = Arc::clone(&service.plugin_registry);
        service.analyze_with_hosts(registry, b"hosts".to_vec(), &CanonicalFolders::default()).expect("the hosts run");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = service.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
        let tree = objects.read_tree(root).expect("the tree reads");
        let state = objects.read_blob(tree.get(STATE).expect("the tree holds the state").1).expect("the state reads");
        let references =
            objects.read_blob(tree.get(REFERENCES).expect("the tree holds the graphs").1).expect("the graphs read");
        let hosted =
            objects.read_blob(tree.get(HOSTED).expect("the tree holds the hosts' state").1).expect("the hosts read");
        let hosted = &hosted[b"keyhosts".len()..];

        let tables = [&state[b"key".len()..], &*references, hosted].map(|blob| {
            bincode::serde::decode_from_slice::<Vec<Word>, _>(blob, bincode::config::standard())
                .expect("the blob's table decodes")
                .0
        });

        assert!(tables[1].iter().any(|word| word.as_bytes().eq_ignore_ascii_case(b"value")));
        for words in &tables {
            assert_eq!(words.iter().collect::<HashSet<_>>().len(), words.len());
        }
        decode_part::<Persisted<'static>>(&state[b"key".len()..]).expect("the state decodes");
        decode_part::<ReferenceGraphs<'static>>(&references).expect("the graphs decode");
        decode_part::<HostedProject<'static>>(hosted).expect("the hosts' state decodes");
    }

    /// A project that extends one prelude class changes that class's copy, so the store keeps the copy in its shared
    /// part and none of the prelude's other entries, which a restore takes from the binary.
    #[test]
    fn a_store_holds_no_prelude_entry_its_analysis_never_changed_and_a_restore_gives_them_back() {
        let failure = "<?php\nclass Failure extends Exception { public function label(): string { return 'a'; } }\n";
        let describe = |kind: &str| {
            format!("<?php\nfunction describe(Failure $failure): {kind} {{ return $failure->getMessage(); }}\n")
        };
        let mut db = make_database(vec![("src/a.php", failure), ("src/b.php", &describe("string"))]);
        let mut service = make_prelude_service(&db);
        service.analyze().expect("the analysis runs");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = service.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
        let tree = objects.read_tree(root).expect("the tree reads");
        let (_, id) = tree.get(SHARED).expect("the tree holds the shared part");
        let stored = objects.read_blob(id).expect("the shared part reads");
        let (_, shared, _) = decode_part::<PartBlob>(&stored).expect("the shared part decodes");
        let (prelude, _) = prelude();

        assert!(shared.class_likes.contains_key(&word("exception")));
        let prelude_classes = shared
            .class_likes
            .iter()
            .filter(|(name, entry)| prelude.class_likes.get(*name).is_some_and(|own| **own == ***entry))
            .count();
        let prelude_functions = shared
            .function_likes
            .iter()
            .filter(|(key, entry)| prelude.function_likes.get(*key).is_some_and(|own| **own == ***entry))
            .count();
        assert_eq!((prelude_classes, prelude_functions), (0, 0));

        db.update(FileId::new(b"src/b.php"), Cow::Owned(describe("int").into_bytes()));
        let mut restored = make_prelude_service(&db);
        let read = restored.restore(&objects, root, b"key", None, &CanonicalFolders::default());
        assert!(read.expect("the state restores"));
        let incremental = restored.analyze_incremental(None).expect("the recheck runs");
        let full = make_prelude_service(&db).analyze().expect("the analysis runs");

        assert!(!full.issues.is_empty());
        let (only_incremental, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incremental.is_empty() && only_full.is_empty(),
            "Only in the restored service's analysis: {only_incremental:?}\nOnly in the full analysis: {only_full:?}"
        );
    }

    /// The hosts' analysis decodes the prelude again, so the store keeps the prelude's entries the analysis without the
    /// hosts held, which is the copy the store compares against.
    #[test]
    fn a_store_with_the_hosts_holds_no_prelude_entry_its_analysis_never_changed() {
        let failure = "<?php\nclass Failure extends Exception { public function label(): string { return 'a'; } }\n";
        let describe = "<?php\nfunction describe(Failure $failure): string { return $failure->getMessage(); }\n";
        let decoded = || {
            let mago_prelude::Prelude { metadata, symbol_references, .. } =
                mago_prelude::Prelude::decode(mago_prelude::ENCODED).expect("the prelude decodes");

            (metadata, symbol_references)
        };
        let db = make_database(vec![("src/a.php", failure), ("src/b.php", describe)]);
        let mut service = IncrementalAnalysisService::new(
            db.read_only(),
            decoded,
            Settings::default(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        );
        service.analyze().expect("the analysis runs");
        let registry = Arc::clone(&service.plugin_registry);
        service.analyze_with_hosts(registry, b"hosts".to_vec(), &CanonicalFolders::default()).expect("the hosts run");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = service.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
        let tree = objects.read_tree(root).expect("the tree reads");
        let (_, id) = tree.get(SHARED).expect("the tree holds the shared part");
        let stored = objects.read_blob(id).expect("the shared part reads");
        let (_, shared, _) = decode_part::<PartBlob>(&stored).expect("the shared part decodes");
        let (prelude, _) = prelude();

        assert!(shared.class_likes.contains_key(&word("exception")));
        let prelude_classes = shared
            .class_likes
            .iter()
            .filter(|(name, entry)| prelude.class_likes.get(*name).is_some_and(|own| **own == ***entry))
            .count();
        let prelude_functions = shared
            .function_likes
            .iter()
            .filter(|(key, entry)| prelude.function_likes.get(*key).is_some_and(|own| **own == ***entry))
            .count();
        assert_eq!((prelude_classes, prelude_functions), (0, 0));
    }

    #[test]
    fn a_stored_part_encodes_to_the_same_bytes_again_and_after_it_is_decoded() {
        use std::fmt::Write;

        let mut methods = String::new();
        let mut values = String::new();
        for n in 0..24u32 {
            let next = (n + 1) % 24;
            writeln!(
                methods,
                "public function m{n}(Value $value): int {{ return $value->v{n}() + $this->m{next}($value); }}"
            )
            .unwrap();
            writeln!(values, "public function v{n}(): int {{ return {n}; }}").unwrap();
        }
        let db = make_database(vec![
            ("src/a.php", format!("<?php\nclass Value {{\n{values}}}\n").leak()),
            ("src/b.php", format!("<?php\nclass User {{\n{methods}}}\n").leak()),
            ("src/c.php", "<?php\nfunction total(User $user, Value $value): int { return $user->m0($value); }\n"),
        ]);
        let mut service = make_service(&db);
        service.analyze().expect("the analysis runs");
        let registry = Arc::clone(&service.plugin_registry);
        service.analyze_with_hosts(registry, b"hosts".to_vec(), &CanonicalFolders::default()).expect("the hosts run");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = service.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
        let tree = objects.read_tree(root).expect("the tree reads");

        let mut differing = Vec::new();
        for (name, _, id) in tree.iter().filter(|(name, ..)| {
            ![STATE, REFERENCES, HOSTED, EFFECT_SUMMARIES, EFFECTS, REACH, USE_FINDINGS, REACHED_FILES].contains(name)
        }) {
            let stored = objects.read_blob(id).expect("the part reads");
            let part = decode_part::<PartBlob>(&stored).expect("the part decodes");
            let once = encode_part(&part).expect("the part encodes");
            let twice = encode_part(&part).expect("the part encodes");
            if once != stored || twice != stored {
                differing.push(String::from_utf8_lossy(name).into_owned());
            }
        }
        let blob = |name: &[u8], prefix: &[u8]| {
            let stored = objects.read_blob(tree.get(name).expect("the tree holds the blob").1).expect("the blob reads");

            stored.strip_prefix(prefix).expect("the blob starts with its key").to_vec()
        };
        let state = blob(STATE, b"key");
        let references = blob(REFERENCES, b"");
        let hosted = blob(HOSTED, b"keyhosts");
        let encoded_again = [
            encode_part(&decode_part::<Persisted<'static>>(&state).expect("the state decodes")),
            encode_part(&decode_part::<ReferenceGraphs<'static>>(&references).expect("the graphs decode")),
            encode_part(&decode_part::<HostedProject<'static>>(&hosted).expect("the hosts' state decodes")),
        ];
        for ((name, stored), again) in
            [(STATE, &state), (REFERENCES, &references), (HOSTED, &hosted)].into_iter().zip(encoded_again)
        {
            if again.expect("the blob encodes") != *stored {
                differing.push(String::from_utf8_lossy(name).into_owned());
            }
        }

        assert_eq!(differing, Vec::<String>::new());
    }

    #[test]
    fn test_incremental_after_signature_change_matches_full() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction compute(): int { return 1; }\n"),
            ("src/b.php", "<?php\nfunction caller(): int { return compute(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(
            FileId::new(b"src/a.php"),
            Cow::Owned(b"<?php\nfunction compute(): string { return 'hello'; }\n".to_vec()),
        );

        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After signature change, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_after_file_deletion_matches_full() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction helper(): int { return 1; }\n"),
            ("src/b.php", "<?php\nfunction main_func(): int { return helper(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.delete(FileId::new(b"src/a.php"));

        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After file deletion, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn a_php_sharp_override_of_a_plain_variadic_method_scanned_again_after_a_deletion_compiles_as_from_scratch() {
        let mut db = make_database(vec![
            (
                "src/Base.php",
                "<?php\n\nnamespace Plain;\n\nclass Base\n{\n    public function append(...$values): static\n    {\n        return $this;\n    }\n}\n",
            ),
            ("src/Other.php", "<?php\n\nnamespace Plain;\n\nclass Other {}\n"),
            (
                "src/Words.sharp",
                "namespace App;\n\nimport Plain.Base;\n\npublic class Words : Base\n{\n    public override Self append(List<Any?> values) => this;\n}\n",
            ),
        ]);
        let mut service = make_service(&db);
        service.analyze().expect("the project analyzes");

        db.delete(FileId::new(b"src/Other.php"));
        service.update_database(db.read_only());
        let pass = service
            .recheck(None, &HashSet::from_iter([FileId::new(b"src/Words.sharp")]), None, &CanonicalFolders::default())
            .expect("the project analyzes over its saved analysis");
        let incremental = service.checked(pass);
        let full = make_service(&db).analyze().expect("the project analyzes from scratch");

        let refused: Vec<_> = incremental
            .issues
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("incompatible-parameter-count"))
            .map(|issue| issue.message.clone())
            .collect();
        assert_eq!(refused, Vec::<String>::new());
        assert_eq!(diff_issues(&incremental.issues, &full.issues), (vec![], vec![]));
    }

    #[test]
    fn test_incremental_after_file_addition_matches_full() {
        let mut db = make_database(vec![("src/a.php", "<?php\nfunction existing(): int { return 1; }\n")]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.add(File::new(
            Cow::Owned(b"src/b.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(b"<?php\nfunction new_func(): int { return existing(); }\n".to_vec()),
        ));

        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis after file addition failed");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis after file addition failed");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After file addition, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_revert_matches_full() {
        let original_content = "<?php\nfunction get_value(): int { return 42; }\n";
        let modified_content = "<?php\nfunction get_value(): string { return 'hello'; }\n";

        let mut db = make_database(vec![
            ("src/a.php", original_content),
            ("src/b.php", "<?php\nfunction use_it(): int { return get_value(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(modified_content.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("incremental analysis after modification failed");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(original_content.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let reverted = service.analyze_incremental(None).expect("incremental analysis after revert failed");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("full analysis after revert failed");

        let (only_incr, only_full) = diff_issues(&reverted.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After revert, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_multiple_cycles_consistent() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction compute(int $x): int { return $x * 2; }\n"),
            ("src/b.php", "<?php\nfunction wrapper(): int { return compute(5); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(
            FileId::new(b"src/a.php"),
            Cow::Owned(b"<?php\nfunction compute(int $x): int { return $x * 3; }\n".to_vec()),
        );
        service.update_database(db.read_only());
        let cycle1 = service.analyze_incremental(None).expect("First incremental analysis failed");
        let cycle2 = service.analyze_incremental(None).expect("Second incremental analysis failed");

        db.update(
            FileId::new(b"src/a.php"),
            Cow::Owned(b"<?php\nfunction compute(int $x): string { return (string)($x * 3); }\n".to_vec()),
        );
        service.update_database(db.read_only());
        let cycle3 = service.analyze_incremental(None).expect("Third incremental analysis failed");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis after multiple cycles failed");

        let (only_incr, only_full) = diff_issues(&cycle3.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After multiple cycles, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );

        assert_eq!(cycle1.issues.len(), cycle2.issues.len(), "No-change cycle should produce same issue count");
    }

    #[test]
    fn test_incremental_class_inheritance_change() {
        let parent_v1 = concat!(
            "<?php\n",
            "class Animal {\n",
            "    public function speak(): string { return 'generic'; }\n",
            "}\n",
        );
        let child = concat!(
            "<?php\n",
            "class Dog extends Animal {\n",
            "    public function bark(): string { return $this->speak(); }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Animal.php", parent_v1), ("src/Dog.php", child)]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let parent_v2 =
            concat!("<?php\n", "class Animal {\n", "    public function speak(): int { return 42; }\n", "}\n",);
        db.update(FileId::new(b"src/Animal.php"), Cow::Owned(parent_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis after class change failed");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis after class change failed");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Class inheritance change: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_type_error_introduced_and_fixed() {
        let a_valid = "<?php\nfunction get_count(): int { return 42; }\n";
        let b_code = "<?php\nfunction print_count(): void { echo get_count() + 1; }\n";

        let mut db = make_database(vec![("src/a.php", a_valid), ("src/b.php", b_code)]);

        let mut service = make_service(&db);
        let initial = service.analyze().expect("Initial analysis failed.");
        let initial_count = initial.issues.len();

        let a_broken = "<?php\nfunction get_count(): string { return 'not a number'; }\n";
        db.update(FileId::new(b"src/a.php"), Cow::Owned(a_broken.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let broken = service.analyze_incremental(None).expect("Incremental analysis after breaking change failed");

        let mut fresh_service = make_service(&db);
        let full_broken = fresh_service.analyze().expect("Full analysis after breaking change failed");
        let (only_incr, only_full) = diff_issues(&broken.issues, &full_broken.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Broken state: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );

        db.update(FileId::new(b"src/a.php"), Cow::Owned(a_valid.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let fixed = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service2 = make_service(&db);
        let full_fixed = fresh_service2.analyze().expect("Full analysis failed.");
        let (only_incr, only_full) = diff_issues(&fixed.issues, &full_fixed.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Fixed state: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );

        assert_eq!(initial_count, fixed.issues.len(), "After fix, issue count should match initial");
    }

    #[test]
    fn test_incremental_multiple_files_changed_simultaneously() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction alpha(): int { return 1; }\n"),
            ("src/b.php", "<?php\nfunction beta(): int { return 2; }\n"),
            ("src/c.php", "<?php\nfunction gamma(): int { return alpha() + beta(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        // Change both a.php and b.php at the same time
        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction alpha(): string { return 'a'; }\n".to_vec()));
        db.update(FileId::new(b"src/b.php"), Cow::Owned(b"<?php\nfunction beta(): string { return 'b'; }\n".to_vec()));

        service.update_database(db.read_only());
        let incremental =
            service.analyze_incremental(None).expect("Incremental analysis after multiple simultaneous changes failed");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis after multiple simultaneous changes failed");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Multiple simultaneous changes: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_parse_error_recovery() {
        let mut db = make_database(vec![("src/a.php", "<?php\nfunction valid(): int { return 1; }\n")]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction broken( { return 1; }\n".to_vec()));
        service.update_database(db.read_only());
        let with_error = service.analyze_incremental(None).expect("Incremental analysis failed.");

        // Should have at least one parse error
        assert!(!with_error.issues.is_empty(), "Parse error should produce at least one issue");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction valid(): int { return 1; }\n".to_vec()));
        service.update_database(db.read_only());
        let fixed = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&fixed.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After parse error recovery: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_symbol_added_to_existing_file() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction first(): int { return 1; }\n"),
            ("src/b.php", "<?php\nfunction caller(): int { return first(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(
            FileId::new(b"src/a.php"),
            Cow::Owned(
                b"<?php\nfunction first(): int { return 1; }\nfunction second(): string { return 'two'; }\n".to_vec(),
            ),
        );
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After symbol addition: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_symbol_removed_from_existing_file() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction first(): int { return 1; }\nfunction second(): string { return 'two'; }\n"),
            ("src/b.php", "<?php\nfunction caller(): int { return first(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction first(): int { return 1; }\n".to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "After symbol removal: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_rapid_edit_cycles_stress() {
        let base_a = "<?php\nfunction compute(int $x): int { return $x * 2; }\n";

        let mut db = make_database(vec![
            ("src/a.php", base_a),
            ("src/b.php", "<?php\nfunction use_compute(): int { return compute(5); }\n"),
            ("src/c.php", "<?php\nfunction chain(): int { return compute(use_compute()); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let edits = [
            "<?php\nfunction compute(int $x): int { return $x * 3; }\n",
            "<?php\nfunction compute(int $x): int { return $x + 1; }\n",
            "<?php\nfunction compute(int $x): string { return (string)$x; }\n",
            base_a,
            "<?php\nfunction compute(int $x): int { return $x * 2; }\nfunction helper(): int { return 0; }\n",
            "<?php\nfunction compute(int $x): int { return $x * 2; }\nfunction helper(): string { return ''; }\n",
            base_a,
            "<?php\nfunction compute(string $x): int { return (int)$x * 2; }\n",
            base_a,
            "<?php\n",
        ];

        for (i, edit) in edits.iter().enumerate() {
            db.update(FileId::new(b"src/a.php"), Cow::Owned(edit.as_bytes().to_vec()));
            service.update_database(db.read_only());
            let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

            let mut fresh_service = make_service(&db);
            let full = fresh_service.analyze().expect("Full analysis failed.");

            let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
            assert!(
                only_incr.is_empty() && only_full.is_empty(),
                "Rapid edit cycle {}: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}",
                i + 1
            );
        }
    }

    #[test]
    fn test_incremental_all_files_changed() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction a(): int { return 1; }\n"),
            ("src/b.php", "<?php\nfunction b(): int { return 2; }\n"),
            ("src/c.php", "<?php\nfunction c(): int { return a() + b(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction a(): string { return 'a'; }\n".to_vec()));
        db.update(FileId::new(b"src/b.php"), Cow::Owned(b"<?php\nfunction b(): string { return 'b'; }\n".to_vec()));
        db.update(
            FileId::new(b"src/c.php"),
            Cow::Owned(b"<?php\nfunction c(): string { return a() . b(); }\n".to_vec()),
        );

        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "All files changed: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_file_replaced_entirely() {
        let mut db = make_database(vec![
            ("src/a.php", "<?php\nfunction old_func(): int { return 1; }\n"),
            ("src/b.php", "<?php\nfunction caller(): int { return old_func(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(
            FileId::new(b"src/a.php"),
            Cow::Owned(
                b"<?php\nclass NewClass {\n    public function method(): string { return 'hello'; }\n}\n".to_vec(),
            ),
        );

        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "File replaced entirely: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    #[test]
    fn test_incremental_empty_to_nonempty_and_back() {
        let mut db = make_database(vec![("src/a.php", "<?php\n"), ("src/b.php", "<?php\nfunction user(): void {}\n")]);

        let mut service = make_service(&db);
        let initial = service.analyze().expect("Full analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction new_thing(): int { return 42; }\n".to_vec()));
        service.update_database(db.read_only());
        let with_content = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full_with = fresh_service.analyze().expect("Full analysis failed.");
        let (only_incr, only_full) = diff_issues(&with_content.issues, &full_with.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Empty to nonempty: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\n".to_vec()));
        service.update_database(db.read_only());
        let back_to_empty = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service2 = make_service(&db);
        let full_empty = fresh_service2.analyze().expect("Full analysis failed.");
        let (only_incr, only_full) = diff_issues(&back_to_empty.issues, &full_empty.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Back to empty: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );

        assert_eq!(
            initial.issues.len(),
            back_to_empty.issues.len(),
            "After reverting to empty, issue count should match initial"
        );
    }

    #[test]
    fn test_memory_stability_body_only_edits() {
        let original =
            "<?php\nclass Greeter {\n    public function greet(string $name): string { return 'Hello ' . $name; }\n}\n";

        let mut db = make_database(vec![
            ("src/greeter.php", original),
            ("src/main.php", "<?php\nfunction main(): void { echo (new Greeter())->greet('world'); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let baseline_refs = service.symbol_references().total_map_entries();
        let baseline_files = service.tracked_file_count();

        for i in 0..50 {
            let edited = format!(
                "<?php\nclass Greeter {{\n    public function greet(string $name): string {{ return 'Hi #{} ' . $name; }}\n}}\n",
                i
            );
            db.update(FileId::new(b"src/greeter.php"), Cow::Owned(edited.into_bytes()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");

            db.update(FileId::new(b"src/greeter.php"), Cow::Owned(original.as_bytes().to_vec()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");
        }

        let final_refs = service.symbol_references().total_map_entries();
        let final_files = service.tracked_file_count();

        assert_eq!(
            baseline_files, final_files,
            "File count should remain stable: baseline={}, final={}",
            baseline_files, final_files
        );

        let diff = (final_refs as i64 - baseline_refs as i64).unsigned_abs();
        assert!(
            diff <= 5,
            "Reference entries should remain stable across body-only edit cycles.\n  Baseline: {}\n  After 100 cycles: {}\n  Growth: {}",
            baseline_refs,
            final_refs,
            diff
        );
    }

    #[test]
    fn test_memory_stability_signature_edits() {
        let original = "<?php\nfunction compute(): int { return 42; }\n";

        let mut db = make_database(vec![
            ("src/compute.php", original),
            ("src/caller.php", "<?php\nfunction caller(): int { return compute(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let baseline_refs = service.symbol_references().total_map_entries();

        for i in 0..30 {
            let edited = format!("<?php\nfunction compute(): string {{ return 'value_{}'; }}\n", i);
            db.update(FileId::new(b"src/compute.php"), Cow::Owned(edited.into_bytes()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");

            db.update(FileId::new(b"src/compute.php"), Cow::Owned(original.as_bytes().to_vec()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");
        }

        let final_refs = service.symbol_references().total_map_entries();
        let diff = (final_refs as i64 - baseline_refs as i64).unsigned_abs();

        assert!(
            diff <= 5,
            "Reference entries should remain stable across signature edit cycles.\n  Baseline: {}\n  After 60 cycles: {}\n  Growth: {}",
            baseline_refs,
            final_refs,
            diff
        );
    }

    #[test]
    fn test_memory_stability_mixed_edits() {
        let base = "<?php\nfunction alpha(): int { return 1; }\n";

        let mut db = make_database(vec![
            ("src/a.php", base),
            ("src/b.php", "<?php\nfunction beta(): int { return alpha(); }\n"),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let baseline_refs = service.symbol_references().total_map_entries();
        let baseline_files = service.tracked_file_count();

        for i in 0..20 {
            let body_edit = format!("<?php\nfunction alpha(): int {{ return {}; }}\n", i);
            db.update(FileId::new(b"src/a.php"), Cow::Owned(body_edit.into_bytes()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");

            db.update(
                FileId::new(b"src/a.php"),
                Cow::Owned(b"<?php\nfunction alpha(): string { return 'x'; }\n".to_vec()),
            );
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");

            db.update(
                FileId::new(b"src/a.php"),
                Cow::Owned(b"<?php\nfunction alpha(): string { return 'x'; }\nfunction extra(): void {}\n".to_vec()),
            );
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");

            db.update(FileId::new(b"src/a.php"), Cow::Owned(base.as_bytes().to_vec()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental analysis failed.");
        }

        let final_refs = service.symbol_references().total_map_entries();
        let final_files = service.tracked_file_count();

        assert_eq!(baseline_files, final_files, "File count drift");
        let diff = (final_refs as i64 - baseline_refs as i64).unsigned_abs();
        assert!(
            diff <= 5,
            "Reference entries should remain stable across mixed edit cycles.\n  Baseline: {}\n  After 80 cycles: {}\n  Growth: {}",
            baseline_refs,
            final_refs,
            diff
        );
    }

    /// Regression test for https://github.com/carthage-software/mago/issues/1178
    ///
    /// Editing an unrelated file (body-only change) must not lose codebase-level
    /// issues from other files (e.g. incompatible return types from class hierarchy).
    #[test]
    fn test_incremental_body_only_unrelated_file_preserves_codebase_issues() {
        let base =
            concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'hello'; }\n", "}\n",);
        let child = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "}\n",
        );
        let unrelated = concat!(
            "<?php\n",
            "class Unrelated {\n",
            "    public function greet(): string { return 'hello'; }\n",
            "}\n",
        );

        let mut db =
            make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/Unrelated.php", unrelated)]);

        let mut service = make_service(&db);
        let initial = service.analyze().expect("Full analysis failed.");

        // Sanity: initial analysis should have at least one issue (incompatible return type).
        let mut fresh_service = make_service(&db);
        let full_initial = fresh_service.analyze().expect("Full analysis failed.");
        assert_eq!(initial.issues.len(), full_initial.issues.len());

        // Body-only change to an unrelated file.
        let unrelated_v2 =
            concat!("<?php\n", "class Unrelated {\n", "    public function greet(): string { return 'hi'; }\n", "}\n",);
        db.update(FileId::new(b"src/Unrelated.php"), Cow::Owned(unrelated_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service2 = make_service(&db);
        let full = fresh_service2.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Body-only change to unrelated file lost codebase issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    /// Regression test for https://github.com/carthage-software/mago/issues/1176
    ///
    /// Editing a file with codebase-level issues (body-only change) must preserve
    /// those codebase-level issues and not lose them after re-population.
    #[test]
    fn test_incremental_body_only_same_file_preserves_codebase_issues() {
        let base = concat!(
            "<?php\n",
            "class Base {\n",
            "    public function process(int $id): string { return 'hello'; }\n",
            "}\n",
        );
        let child = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(int $id): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        // Body-only change to Child.php (modify method body, keep signature).
        let child_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(int $id): float { return 2.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Body-only change to file with codebase issues lost them.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    /// A comment hides no issue: the codebase-level issue an `@mago-expect` comment names stays reported, on the first
    /// run and on later incremental runs.
    #[test]
    fn test_a_mago_expect_comment_hides_no_codebase_issue() {
        let child = concat!(
            "<?php\n",
            "class Base {}\n",
            "// @mago-expect analysis:invalid-extends-tag\n",
            "/** @extends Missing<int> */\n",
            "final class Child extends Base {}\n",
        );
        let unrelated = "<?php\nfunction greet(): string { return 'hello'; }\n";
        let mut db = make_database(vec![("src/Child.php", child), ("src/Unrelated.php", unrelated)]);
        let reported = |issues: &IssueCollection| {
            issues
                .iter()
                .filter_map(|issue| issue.code.clone())
                .filter(|code| code == "invalid-extends-tag")
                .collect::<Vec<_>>()
        };

        let mut service = make_service(&db);
        let initial = service.analyze().expect("Full analysis failed.");
        assert_eq!(reported(&initial.issues), ["invalid-extends-tag"]);

        db.update(
            FileId::new(b"src/Unrelated.php"),
            Cow::Owned(b"<?php\nfunction greet(): string { return 'hi'; }\n".to_vec()),
        );
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(reported(&incremental.issues), ["invalid-extends-tag"]);
    }

    /// Regression test: signature change in one file must preserve codebase-level
    /// issues in other files that are not affected by the change.
    #[test]
    fn test_incremental_signature_change_preserves_unaffected_codebase_issues() {
        let base =
            concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'hello'; }\n", "}\n",);
        let child = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "}\n",
        );
        // Independent class in a separate file - signature change here should
        // not affect the codebase issues for Base/Child hierarchy.
        let other =
            concat!("<?php\n", "class Other {\n", "    public function compute(): int { return 42; }\n", "}\n",);
        let user = concat!(
            "<?php\n",
            "class OtherUser {\n",
            "    public function run(): int { return (new Other())->compute(); }\n",
            "}\n",
        );

        let mut db = make_database(vec![
            ("src/Base.php", base),
            ("src/Child.php", child),
            ("src/Other.php", other),
            ("src/OtherUser.php", user),
        ]);

        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        // Signature change to Other.php (unrelated to Base/Child hierarchy).
        let other_v2 = concat!(
            "<?php\n",
            "class Other {\n",
            "    public function compute(): string { return 'hello'; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Other.php"), Cow::Owned(other_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Signature change in unrelated file lost codebase issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    /// Regression test: body-only change in a child class must re-populate its metadata
    /// so the analyzer can still detect incompatible return types, undefined method calls, etc.
    #[test]
    fn test_incremental_body_only_change_in_child_class_preserves_analysis() {
        let base =
            concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'base'; }\n", "}\n",);
        let child_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_service(&db);
        let initial = service.analyze().expect("Full analysis failed.");

        // Body-only change: add a statement inside the method body.
        let child_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { echo 'hi'; return 1.0; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Body-only change in child class lost analysis issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );

        // Ensure we didn't lose issues compared to initial analysis
        // (the incompatible-return-type should still be present).
        assert!(
            incremental.issues.len() >= initial.issues.len(),
            "Body-only change reduced issue count from {} to {}",
            initial.issues.len(),
            incremental.issues.len()
        );
    }

    /// Regression test: signature change (adding #[Override]) must not lose unrelated
    /// per-file analyzer issues like unused-method.
    #[test]
    fn test_incremental_signature_change_override_preserves_unused_method() {
        let base =
            concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'base'; }\n", "}\n",);
        let child_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_service(&db);
        service.analyze().expect("Initial analysis failed.");

        // Signature change: add #[Override] attribute.
        let child_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    #[\\Override] public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Signature change (add Override) lost issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    fn make_service_with_settings(db: &Database<'_>, settings: Settings) -> IncrementalAnalysisService {
        IncrementalAnalysisService::new(
            db.read_only(),
            Default::default,
            settings,
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        )
    }

    /// Regression test: body-only change followed by signature change must not lose issues.
    /// This reproduces the exact user scenario: first add `$this->something()` (body-only),
    /// then add `#[Override]` (signature change).
    #[test]
    fn test_incremental_body_then_signature_change_preserves_all_issues() {
        let settings =
            Settings { check_missing_override: true, find_unused_parameters: true, diff: true, ..Default::default() };

        let base = concat!(
            "<?php\n",
            "class Base {\n",
            "    public function process(int $id): string { return 'base'; }\n",
            "}\n",
        );
        let child_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(int $id): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_service_with_settings(&db, settings.clone());
        service.analyze().expect("Initial analysis failed.");

        // Cycle 1: body-only change - add $this->something() call.
        let child_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(int $id): float { $this->something(); return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let cycle1 = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh1 = make_service_with_settings(&db, settings.clone());
        let full1 = fresh1.analyze().expect("Full analysis failed.");
        let (only_incr1, only_full1) = diff_issues(&cycle1.issues, &full1.issues);
        assert!(
            only_incr1.is_empty() && only_full1.is_empty(),
            "Cycle 1 (body-only) mismatch.\n  Only in incremental: {only_incr1:?}\n  Only in full: {only_full1:?}"
        );

        // Cycle 2: signature change - add #[Override] attribute.
        let child_v3 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    #[\\Override] public function process(int $id): float { $this->something(); return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v3.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let child_id = FileId::new(b"src/Child.php");
        let cycle2 = service
            .analyze_incremental(Some(&[child_id]))
            .expect("Incremental analysis failed after signature change following body-only change.");

        let mut fresh2 = make_service_with_settings(&db, settings);
        let full2 = fresh2.analyze().expect("Full analysis failed.");

        let (only_incr2, only_full2) = diff_issues(&cycle2.issues, &full2.issues);
        assert!(
            only_incr2.is_empty() && only_full2.is_empty(),
            "Cycle 2 (signature change after body-only) mismatch.\n  Only in incremental: {only_incr2:?}\n  Only in full: {only_full2:?}"
        );
    }

    fn watch_settings() -> Settings {
        Settings {
            diff: true,
            find_unused_definitions: true,
            find_unused_parameters: true,
            check_missing_override: true,
            ..Default::default()
        }
    }

    fn make_watch_service(db: &Database<'_>) -> IncrementalAnalysisService {
        make_service_with_settings(db, watch_settings())
    }

    fn prelude() -> (CodebaseMetadata, SymbolReferences) {
        let mago_prelude::Prelude { metadata, symbol_references, .. } = crate::service::PRELUDE.clone();

        (metadata, symbol_references)
    }

    /// A watch service over the prelude, which declares the standard library's marks and engine functions.
    fn make_library_watch_service(db: &Database<'_>) -> IncrementalAnalysisService {
        IncrementalAnalysisService::new(
            db.read_only(),
            prelude,
            watch_settings(),
            ParserSettings::default(),
            Arc::clone(&PLUGIN_REGISTRY),
        )
    }

    /// Compare incremental analysis against a fresh full analysis.
    /// Panics with a detailed diff if they disagree.
    fn assert_matches_full(service: &IncrementalAnalysisService, db: &Database<'_>, context: &str) {
        assert_matches_full_with(service, db, context, make_watch_service);
    }

    /// Compare incremental analysis against a fresh full analysis of a service `make` builds.
    fn assert_matches_full_with(
        service: &IncrementalAnalysisService,
        db: &Database<'_>,
        context: &str,
        make: fn(&Database<'_>) -> IncrementalAnalysisService,
    ) {
        let incremental_issues = service.collect_all_issues();
        let mut fresh = make(db);
        let full = fresh.analyze().expect("Full analysis failed.");
        let (only_incr, only_full) = diff_issues(&incremental_issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "[{context}] incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
        );
    }

    /// A class alias whose target changes, that is removed, or that is added again re-analyzes the file that declares
    /// it and each file that names it, and leaves the other files as they were.
    #[test]
    fn test_watch_class_alias_target_changes() {
        let real = concat!(
            "<?php\n",
            "class First { public function value(): int { return 1; } }\n",
            "class Second { public function value(): string { return ''; } }\n",
        );
        let alias = |target: &str| format!("<?php\nclass_alias({target}::class, Alias::class);\n");
        let consumer = concat!(
            "<?php\n",
            "function consume(Alias $value): int { return $value->value(); }\n",
            "consume(new First());\n",
        );
        let other = "<?php\nfunction other(): int { return 1; }\n";
        let alias_id = FileId::new(b"src/Alias.php");
        let rechecked = HashSet::from_iter([alias_id, FileId::new(b"src/Consumer.php")]);

        let mut db = make_database(vec![
            ("src/Real.php", real),
            ("src/Alias.php", alias("First").as_str()),
            ("src/Consumer.php", consumer),
            ("src/Other.php", other),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial class alias");

        for (contents, context) in [
            (alias("Second"), "changed class alias target"),
            ("<?php\n".to_owned(), "removed class alias"),
            (alias("First"), "the class alias is added again"),
        ] {
            db.update(alias_id, Cow::Owned(contents.into_bytes()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental failed.");
            assert_eq!(service.analyzed_files, rechecked, "{context}");
            assert_matches_full(&service, &db, context);
        }
    }

    /// A body edit changes what every caller's body reaches, so the warm run re-analyzes only the edited file and
    /// the solve over every cached summary reports the law in the unchanged file, which reaches the edit through a
    /// method.
    #[test]
    fn test_watch_body_edit_reaches_an_unchanged_files_law() {
        let order = |price: &str| {
            format!(
                "namespace App;\n\nimport Acme.Chrono;\n\npublic class Order\n{{\n    public int price() => {price};\n}}\n"
            )
        };
        let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total() => this.order.price();\n\n    law totaled(Cart cart) => cart.total() > 0;\n}\n";
        let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
        let now = "<?php\nnamespace Acme\\Chrono;\nfunction now(): int { return time(); }\n";
        let order_id = FileId::new(b"src/Order.sharp");
        let mut db = make_database(vec![
            ("src/Order.sharp", order("1").as_str()),
            ("src/Cart.sharp", cart),
            ("src/Clock.sharp", clock),
            ("src/Acme/Chrono/now.php", now),
        ]);
        let impure_laws = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.code.as_deref() == Some("impure-law"))
                .map(|issue| issue.message.clone())
                .collect::<Vec<_>>()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(impure_laws(&service), Vec::<String>::new());

        db.update(order_id, Cow::Owned(order("Chrono.now()").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
        assert_eq!(
            impure_laws(&service),
            [
                "Law `totaled` reaches `Order.price`, which calls `Chrono.now` with the effect `Clock`. Laws hold only over pure code."
            ]
        );
        assert_eq!(service.analyzed_files, HashSet::from_iter([order_id]));
        assert_matches_full(&service, &db, "Order.price calls now");

        db.update(order_id, Cow::Owned(order("1").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
        assert_eq!(impure_laws(&service), Vec::<String>::new());
        assert_eq!(service.analyzed_files, HashSet::from_iter([order_id]));
        assert_matches_full(&service, &db, "Order.price returns 1 again");
    }

    /// A law check after an edit checks only the laws whose reach the edit analyzed again: an edit no law reaches keeps
    /// the last check's refusals with no walk of the reach, and an edit a law reaches gives the refusal a service that
    /// analyzed from scratch gives.
    #[test]
    fn a_law_check_after_an_edit_checks_only_the_laws_it_reaches() {
        let order =
            |price: &str| format!("namespace App;\n\npublic class Order\n{{\n    public int price() => {price};\n}}\n");
        let other =
            |value: &str| format!("namespace App;\n\npublic class Other\n{{\n    public int value() => {value};\n}}\n");
        let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total() => this.order.price();\n\n    law totaled(Cart cart) => cart.total() > 0;\n}\n";
        let order_id = FileId::new(b"src/Order.sharp");
        let other_id = FileId::new(b"src/Other.sharp");
        let mut db = make_database(vec![
            ("src/Order.sharp", order("1").as_str()),
            ("src/Cart.sharp", cart),
            ("src/Other.sharp", other("1").as_str()),
        ]);
        let refusals = |service: &mut IncrementalAnalysisService| {
            let mut messages: Vec<String> = service
                .law_refusals()
                .expect("the laws are checked")
                .into_values()
                .flatten()
                .map(|issue| issue.message)
                .collect();
            messages.sort_unstable();
            messages
        };
        let walks =
            |service: &IncrementalAnalysisService| service.reach_walks.load(std::sync::atomic::Ordering::Relaxed);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        let first = refusals(&mut service);

        db.update(other_id, Cow::Owned(other("2").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[other_id])).expect("Incremental analysis failed.");
        assert_eq!(refusals(&mut service), first);
        assert_eq!(walks(&service), 1, "the law checks' walks of the reach");

        db.update(order_id, Cow::Owned(order("\"one\"").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
        let mut fresh = make_watch_service(&db);
        fresh.analyze().expect("Fresh analysis failed.");
        let from_scratch = refusals(&mut fresh);
        assert_ne!(from_scratch, first, "the edit gives the law a refusal");
        assert_eq!(refusals(&mut service), from_scratch);
    }

    /// A member named by an expression, as `this.payments.{"fee"}`, is a parse refusal, so its read reaches no member of
    /// the effect class, and a law on a later line that reaches the getter adds nothing beside the refusal.
    #[test]
    fn test_a_member_named_by_an_expression_gives_a_law_no_effect() {
        let payments =
            "namespace App;\n\npublic effect abstract class Payments\n{\n    public abstract int fee { get; }\n}\n";
        let checkout = "namespace App;\n\npublic class Checkout\n{\n    public Checkout(private Payments payments) { }\n\n    public int total => this.payments.{\"fee\"};\n\n    law totaled(Checkout checkout) => checkout.total > 0;\n}\n";
        let db = make_database(vec![("src/Payments.sharp", payments), ("src/Checkout.sharp", checkout)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let codes: Vec<_> = service.collect_all_issues().iter().filter_map(|issue| issue.code.clone()).collect();
        assert_eq!(codes, ["parse"]);
    }

    /// Spec section 5's too-wide warning reads the uses of every file, so a use another namespace's file adds or drops
    /// changes the warning in the member's file, which the warm run does not analyze again.
    #[test]
    fn test_watch_a_use_in_another_file_decides_the_too_wide_warning() {
        let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n";
        let page = |body: &str| {
            format!(
                "namespace App.Web;\n\nimport App.Shop.Cart;\n\nclass Page\n{{\n    public int show(Cart cart) => {body};\n}}\n"
            )
        };
        let page_id = FileId::new(b"src/Web/Page.sharp");
        // The warning runs in a project, whose files the loader marks from its composer.json.
        let mut db = make_database(vec![]);
        for (name, contents) in [("src/Shop/Cart.sharp", cart.to_owned()), ("src/Web/Page.sharp", page("0"))] {
            let mut file = File::new(
                Cow::Owned(name.as_bytes().to_vec()),
                FileType::Host,
                None,
                Cow::Owned(contents.into_bytes()),
            );
            file.is_project = true;
            db.add(file);
        }
        let too_wide = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
                .map(|issue| issue.message.clone())
                .collect::<Vec<_>>()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(too_wide(&service), ["`Cart.total` is public, and nothing outside `Cart` uses it."]);

        db.update(page_id, Cow::Owned(page("cart.total()").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[page_id])).expect("Incremental analysis failed.");
        assert_eq!(too_wide(&service), Vec::<String>::new());
        assert_eq!(service.analyzed_files, HashSet::from_iter([page_id]));
        assert_matches_full(&service, &db, "Page calls Cart.total");

        // The skipped user's use still counts when only the member's file is analyzed again.
        let cart_id = FileId::new(b"src/Shop/Cart.sharp");
        db.update(cart_id, Cow::Owned(cart.replace("=> 1", "=> 2").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[cart_id])).expect("Incremental analysis failed.");
        assert_eq!(too_wide(&service), Vec::<String>::new());
        assert_eq!(service.analyzed_files, HashSet::from_iter([cart_id]));
        assert_matches_full(&service, &db, "Cart.total returns 2");

        db.update(page_id, Cow::Owned(page("0").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[page_id])).expect("Incremental analysis failed.");
        assert_eq!(too_wide(&service), ["`Cart.total` is public, and nothing outside `Cart` uses it."]);
        assert_eq!(service.analyzed_files, HashSet::from_iter([page_id]));
        assert_matches_full(&service, &db, "Page no longer calls Cart.total");
    }

    /// A body records the effects its `extern` declarations list, so an edit of a declaration changes the summaries
    /// of every file that calls what it declares: the watch analyzes again the file of the declaration, the file of
    /// what it declares and each file that calls it, and leaves the other files as they were.
    #[test]
    fn test_watch_extern_edit_reaches_every_caller() {
        let clock = |uses: &str| format!("namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now{uses};\n");
        let report = "namespace App;\n\nimport Acme.Chrono;\n\npublic class Report\n{\n    law stamped() => Chrono.now() > 0;\n}\n";
        let now = "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int { return time(); }\n";
        let clock_id = FileId::new(b"src/Clock.sharp");
        let mut db = make_database(vec![
            ("src/Clock.sharp", clock("").as_str()),
            ("src/Report.sharp", report),
            ("src/Acme/Chrono/now.php", now),
            ("src/Other.sharp", "namespace App;\n\npublic class Other\n{\n}\n"),
        ]);
        let rechecked =
            HashSet::from_iter([clock_id, FileId::new(b"src/Report.sharp"), FileId::new(b"src/Acme/Chrono/now.php")]);
        let impure_laws = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.code.as_deref() == Some("impure-law")).count()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(impure_laws(&service), 0);

        db.update(clock_id, Cow::Owned(clock(" uses Clock").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[clock_id])).expect("Incremental analysis failed.");
        assert_eq!(impure_laws(&service), 1);
        assert_eq!(service.analyzed_files, rechecked, "now uses Clock");
        assert_matches_full(&service, &db, "now uses Clock");

        db.update(clock_id, Cow::Owned(clock("").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[clock_id])).expect("Incremental analysis failed.");
        assert_eq!(impure_laws(&service), 0);
        assert_eq!(service.analyzed_files, rechecked, "now is pure again");
        assert_matches_full(&service, &db, "now is pure again");
    }

    /// Spec section 32: a module's check reads the modules of other folders, so an edit, a deletion or an addition of
    /// a module makes the warm run check every module again. `app/Shop/Module.sharp` binds the singleton `Panel` of
    /// `App.Shop.Admin`, whose `Mailer` comes from `App.Shop.Admin`'s module when it binds one and else from
    /// `App.Shop`'s scoped `Mailer`.
    #[test]
    fn test_watch_module_edit_deletion_or_addition_checks_every_module_again() {
        let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
        let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
        let panel = "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
        let shop = "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\nimport App.Shop.Admin.Panel;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n    singleton Panel = Panel;\n}\n";
        let admin = |lifetime: &str| {
            format!(
                "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n    {lifetime} Mailer = SmtpMailer;\n}}\n"
            )
        };
        let admin_id = FileId::new(b"app/Shop/Admin/Module.sharp");
        let mut db = make_database(vec![
            ("app/Mail/Mailer.sharp", mailer),
            ("app/Mail/SmtpMailer.sharp", smtp),
            ("app/Shop/Admin/Panel.sharp", panel),
            ("app/Shop/Module.sharp", shop),
            ("app/Shop/Admin/Module.sharp", admin("singleton").as_str()),
        ]);
        let captive = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.code.as_deref() == Some("captive-service")).count()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(captive(&service), 0);

        db.update(admin_id, Cow::Owned(admin("scoped").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[admin_id])).expect("Incremental analysis failed.");
        assert_eq!(captive(&service), 1, "the edited module binds a scoped Mailer");
        assert_matches_full(&service, &db, "the Admin module binds a scoped Mailer");

        db.update(admin_id, Cow::Owned(admin("singleton").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[admin_id])).expect("Incremental analysis failed.");
        assert_eq!(captive(&service), 0, "the edited module binds a singleton Mailer again");

        db.delete(admin_id);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(captive(&service), 1, "Panel takes App.Shop's scoped Mailer");
        assert_matches_full(&service, &db, "the Admin module is deleted");

        db.add(File::new(
            Cow::Owned(b"app/Shop/Admin/Module.sharp".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(admin("singleton").into_bytes()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(captive(&service), 0, "the added module binds a singleton Mailer");
        assert_matches_full(&service, &db, "the Admin module is added again");
    }

    /// A newline appended to a module file leaves its module as it was, so the watch rechecks that file alone.
    #[test]
    fn test_watch_a_newline_in_a_module_file_rechecks_that_file_alone() {
        let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
        let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
        let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
        let shop = "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n}\n";
        let shop_id = FileId::new(b"app/Shop/Module.sharp");
        let mut db = make_database(vec![
            ("app/Mail/Mailer.sharp", mailer),
            ("app/Mail/SmtpMailer.sharp", smtp),
            ("app/Shop/Panel.sharp", panel),
            ("app/Shop/Module.sharp", shop),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(shop_id, Cow::Owned(format!("{shop}\n").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");
        assert_eq!(service.analyzed_files, HashSet::from_iter([shop_id]));
        assert_matches_full(&service, &db, "a newline is appended to the Shop module");
    }

    /// An imports line added to a module re-analyzes the files of the module's namespace and every module file, and
    /// leaves the other namespaces' files as they were.
    #[test]
    fn test_watch_an_imports_line_added_to_a_module_rechecks_its_namespace_and_the_module_files() {
        let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
        let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
        let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
        let shop = |imports: &str| {
            format!(
                "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n{imports}    scoped Mailer = SmtpMailer;\n}}\n"
            )
        };
        let mail = "namespace App.Mail;\n\nmodule\n{\n}\n";
        let shop_id = FileId::new(b"app/Shop/Module.sharp");
        let mut db = make_database(vec![
            ("app/Mail/Mailer.sharp", mailer),
            ("app/Mail/SmtpMailer.sharp", smtp),
            ("app/Mail/Module.sharp", mail),
            ("app/Shop/Panel.sharp", panel),
            ("app/Shop/Module.sharp", shop("").as_str()),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        let before = service.collect_all_issues();

        db.update(shop_id, Cow::Owned(shop("    imports App.Billing;\n").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");

        assert_ne!(
            diff_issues(&service.collect_all_issues(), &before),
            (Vec::new(), Vec::new()),
            "the edit changes what Panel reports"
        );
        assert_eq!(
            service.analyzed_files,
            HashSet::from_iter([shop_id, FileId::new(b"app/Shop/Panel.sharp"), FileId::new(b"app/Mail/Module.sharp")])
        );
        assert_matches_full(&service, &db, "the Shop module gains an imports line");
    }

    /// A binding whose lifetime changes re-analyzes the files of its module's namespace and every module file.
    #[test]
    fn test_watch_a_binding_s_new_lifetime_rechecks_its_module_s_namespace_and_the_module_files() {
        let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
        let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
        let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
        let shop = |lifetime: &str| {
            format!(
                "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n    {lifetime} Mailer = SmtpMailer;\n}}\n"
            )
        };
        let mail = "namespace App.Mail;\n\nmodule\n{\n}\n";
        let shop_id = FileId::new(b"app/Shop/Module.sharp");
        let mut db = make_database(vec![
            ("app/Mail/Mailer.sharp", mailer),
            ("app/Mail/SmtpMailer.sharp", smtp),
            ("app/Mail/Module.sharp", mail),
            ("app/Shop/Panel.sharp", panel),
            ("app/Shop/Module.sharp", shop("scoped").as_str()),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(shop_id, Cow::Owned(shop("transient").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");

        assert_eq!(
            service.analyzed_files,
            HashSet::from_iter([shop_id, FileId::new(b"app/Shop/Panel.sharp"), FileId::new(b"app/Mail/Module.sharp")])
        );
        assert_matches_full(&service, &db, "the Shop module's binding becomes transient");
    }

    /// A signature edit re-analyzes its file in watch mode, and the methods it did not touch keep what they do.
    #[test]
    fn test_watch_signature_edit_keeps_the_effects_of_the_files_other_methods() {
        let order = |extra: &str| {
            format!(
                "namespace App;\n\nimport Acme.Chrono;\n\npublic class Order\n{{\n    public int price() => Chrono.now();\n{extra}}}\n"
            )
        };
        let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total() => this.order.price();\n\n    law totaled(Cart cart) => cart.total() > 0;\n}\n";
        let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
        let now = "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int { return time(); }\n";
        let order_id = FileId::new(b"src/Order.sharp");
        let mut db = make_database(vec![
            ("src/Order.sharp", order("").as_str()),
            ("src/Cart.sharp", cart),
            ("src/Clock.sharp", clock),
            ("src/Acme/Chrono/now.php", now),
        ]);
        let impure_laws = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.code.as_deref() == Some("impure-law")).count()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(impure_laws(&service), 1);

        db.update(order_id, Cow::Owned(order("\n    public int discount() => 0;\n").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
        assert_eq!(impure_laws(&service), 1);
        assert_matches_full(&service, &db, "Order gains discount");
    }

    /// The standard library's reflection classes, whose `attributes<T>()` and `defaultValue()` read the whole program,
    /// and its `Json`, whose `parse<T>()` takes a type argument, reads no attributes and gives a `Result`.
    const LIBRARY: [(&str, &str); 12] = [
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ClassMembers.sharp",
            include_str!("../../../../../composer/library/Sharp/ClassMembers.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Field.sharp",
            include_str!("../../../../../composer/library/Sharp/Field.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Method.sharp",
            include_str!("../../../../../composer/library/Sharp/Method.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Parameter.sharp",
            include_str!("../../../../../composer/library/Sharp/Parameter.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Property.sharp",
            include_str!("../../../../../composer/library/Sharp/Property.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Visibility.sharp",
            include_str!("../../../../../composer/library/Sharp/Visibility.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Internal/Builtins.sharp",
            include_str!("../../../../../composer/library/Sharp/Internal/Builtins.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Encoding/Json.sharp",
            include_str!("../../../../../composer/library/Sharp/Encoding/Json.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Encoding/JsonValue.sharp",
            include_str!("../../../../../composer/library/Sharp/Encoding/JsonValue.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Result.sharp",
            include_str!("../../../../../composer/library/Sharp/Result.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Error.sharp",
            include_str!("../../../../../composer/library/Sharp/Error.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ParseError.sharp",
            include_str!("../../../../../composer/library/Sharp/ParseError.sharp"),
        ),
    ];

    fn incompatible_effects(service: &IncrementalAnalysisService) -> Vec<String> {
        service
            .collect_all_issues()
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("incompatible-effects"))
            .map(|issue| issue.message.clone())
            .collect()
    }

    fn add_file(db: &mut Database<'static>, name: &str, contents: &str) {
        db.add(File::new(
            Cow::Owned(name.as_bytes().to_vec()),
            FileType::Host,
            None,
            Cow::Owned(contents.as_bytes().to_vec()),
        ));
    }

    /// A database of `files` and the standard library's classes `LIBRARY` holds, each marked as the standard library's.
    fn make_library_database(files: Vec<(&str, &str)>) -> Database<'static> {
        let mut db = make_database(files);
        for (name, contents) in LIBRARY {
            let mut file =
                File::new(Cow::Borrowed(name.as_bytes()), FileType::Host, None, Cow::Borrowed(contents.as_bytes()));
            file.is_standard_library = true;
            db.add(file);
        }

        db
    }

    /// Spec sections 1 and 25: `attributes<Column>()` of a PHP# attribute class is pure only while no plain PHP class
    /// extends `Column`, so a plain PHP descendant added in another file refuses the pure caller in a watch, as a full
    /// analysis refuses it, though the caller's file is unchanged. A call that takes a class as its type argument and
    /// reads no attributes, as `Json.parse<Order>()`, keeps its file unanalyzed when the class gains a descendant.
    #[test]
    fn test_watch_a_plain_descendant_of_an_attribute_class_refuses_its_pure_reader() {
        let column = "namespace App;\n\n[Attribute]\npublic class Column\n{\n    public Column(public string name { get; } = \"\") { }\n}\n";
        let ledger = "namespace App;\n\npublic interface Ledger\n{\n    bool marked(Class<Object> type);\n}\n";
        let entry = "namespace App;\n\n[Column(\"entries\")]\npublic class Entry : Ledger\n{\n    public bool marked(Class<Object> type) => type.attributes<Column>().count() > 0;\n}\n";
        let order = "namespace App;\n\npublic class Order\n{\n    public Order(public int id { get; }) { }\n}\n";
        let orders = "namespace App;\n\nimport Sharp.Encoding.Json;\n\npublic class Orders\n{\n    public Order read(string json) => Json.parse<Order>(json).unwrap();\n}\n";
        let loud = "<?php\n\nnamespace Lib;\n\nclass LoudColumn extends \\App\\Column\n{\n    public function __construct()\n    {\n        echo \"loud\\n\";\n        parent::__construct(\"loud\");\n    }\n}\n";
        let big_order = "<?php\n\nnamespace Lib;\n\nclass BigOrder extends \\App\\Order\n{\n}\n";
        let files = [
            ("src/App/Column.sharp", column),
            ("src/App/Ledger.sharp", ledger),
            ("src/App/Entry.sharp", entry),
            ("src/App/Order.sharp", order),
            ("src/App/Orders.sharp", orders),
        ];
        let mut db = make_library_database(files.to_vec());
        let mut service = make_library_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(incompatible_effects(&service), Vec::<String>::new());

        add_file(&mut db, "src/Lib/LoudColumn.php", loud);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(
            incompatible_effects(&service),
            [
                "`Entry.marked` reaches `ClassMembers.attributes`, which may have every effect, so the pure `Ledger.marked` cannot accept it."
            ]
        );
        assert_matches_full_with(&service, &db, "a plain descendant of Column added", make_library_watch_service);

        add_file(&mut db, "src/Lib/BigOrder.php", big_order);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert!(!service.analyzed_files.contains(&FileId::new(b"src/App/Orders.sharp")));
        assert_matches_full_with(&service, &db, "a plain descendant of Order added", make_library_watch_service);
    }

    /// Spec sections 1 and 25: a generic helper that reads `attributes<TAttribute>()` has the effects of the class each
    /// call names, so a plain PHP descendant of `Column` added in another file refuses the pure caller of
    /// `Marks.marked<Column>(…)` in a watch, as a full analysis refuses it, though neither the helper's file nor the
    /// caller's changed.
    #[test]
    fn test_watch_a_plain_descendant_of_an_attribute_class_refuses_a_generic_helper_s_pure_caller() {
        let column = "namespace App;\n\n[Attribute]\npublic class Column\n{\n    public Column(public string name { get; } = \"\") { }\n}\n";
        let marks = "namespace App;\n\npublic static class Marks\n{\n    public static List<TAttribute> marked<TAttribute : Object>(Method method) => method.attributes<TAttribute>();\n}\n";
        let checker = "namespace App;\n\npublic interface Checker\n{\n    int count(Method method);\n}\n";
        let counted = "namespace App;\n\npublic class Counted : Checker\n{\n    public int count(Method method) => Marks.marked<Column>(method).count();\n}\n";
        let loud = "<?php\n\nnamespace Lib;\n\nclass LoudColumn extends \\App\\Column\n{\n    public function __construct()\n    {\n        echo \"loud\\n\";\n        parent::__construct(\"loud\");\n    }\n}\n";
        let files = [
            ("src/App/Column.sharp", column),
            ("src/App/Marks.sharp", marks),
            ("src/App/Checker.sharp", checker),
            ("src/App/Counted.sharp", counted),
        ];
        let mut db = make_library_database(files.to_vec());
        let mut service = make_library_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(incompatible_effects(&service), Vec::<String>::new());

        add_file(&mut db, "src/Lib/LoudColumn.php", loud);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(
            incompatible_effects(&service),
            [
                "`Counted.count` reaches `Method.attributes`, which may have every effect, so the pure `Checker.count` cannot accept it."
            ]
        );
        assert_matches_full_with(&service, &db, "a plain descendant of Column added", make_library_watch_service);
    }

    /// Spec section 29: `defaultValue()` has the effects of every initial value the program declares that is not
    /// constant, so a static's initial value added in another file that calls `Stamp.now()`, which reads the clock,
    /// refuses the pure caller in a watch, as a full analysis refuses it, though the caller's file is unchanged. A
    /// constructor has no effects, so the clock read is a static method's.
    #[test]
    fn test_watch_an_initial_value_with_an_effect_refuses_a_pure_default_reader() {
        let ledger = "namespace App;\n\npublic interface Ledger\n{\n    bool marked(Class<Object> type);\n}\n";
        let values = "namespace App;\n\npublic class Values : Ledger\n{\n    public int count { get; set; } = 0;\n\n    public bool marked(Class<Object> type) => type.properties()[0].defaultValue() is int;\n}\n";
        let stamp = "namespace App;\n\nimport Acme.Chrono;\n\npublic class Stamp\n{\n    public static Stamp now()\n    {\n        Chrono.now();\n\n        return new Stamp();\n    }\n}\n";
        let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
        let now = "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int { return time(); }\n";
        let kept =
            "namespace App;\n\npublic class Kept\n{\n    public static Stamp stamp { get; set; } = Stamp.now();\n}\n";
        let files = [
            ("src/App/Ledger.sharp", ledger),
            ("src/App/Values.sharp", values),
            ("src/App/Stamp.sharp", stamp),
            ("src/App/Stubs/Clock.sharp", clock),
            ("src/Acme/Chrono/now.php", now),
        ];
        let mut db = make_library_database(files.to_vec());
        let mut service = make_library_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(incompatible_effects(&service), Vec::<String>::new());

        add_file(&mut db, "src/App/Kept.sharp", kept);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(
            incompatible_effects(&service),
            [
                "`Values.marked` reaches `Stamp.now`, which calls `Chrono.now` with the effect `Clock`, so the pure `Ledger.marked` cannot accept it."
            ]
        );
        assert_matches_full_with(&service, &db, "an initial value creating a Stamp added", make_library_watch_service);
    }

    /// A library edit that adds or drops a member a project file calls changes that file's diagnostics, though nothing
    /// in the project file changed.
    #[test]
    fn test_watch_library_member_change_reaches_a_project_caller() {
        let date = |member: &str| {
            format!(
                "namespace Sharp.Time;\n\npublic static class Date\n{{\n    {member}\n    public static int? parse(string text) => null;\n}}\n"
            )
        };
        let format = "public static string format(int timestamp, string pattern) => global.date(pattern, timestamp);";
        let clock = "namespace App;\n\nimport Sharp.Time.Date;\n\npublic class Clock\n{\n    public string year() => Date.format(0, \"Y\");\n}\n";
        // The test codebase has no PHP stubs, so it declares the PHP function the library calls.
        let php_date =
            "<?php\n\nfunction date(string $format, ?int $timestamp = null): string\n{\n    return $format;\n}\n";

        let mut db = make_database(vec![("src/Clock.sharp", clock), ("src/date.php", php_date)]);
        let mut file = File::new(
            Cow::Borrowed(&b"library/Sharp/Time/Date.sharp"[..]),
            FileType::Host,
            None,
            Cow::Owned(date("").into_bytes()),
        );
        file.is_standard_library = true;
        db.add(file);
        let missing = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.code.as_deref() == Some("non-existent-method"))
                .count()
        };
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(missing(&service), 1);

        db.update(FileId::new(b"library/Sharp/Time/Date.sharp"), Cow::Owned(date(format).into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(missing(&service), 0);
        assert_matches_full(&service, &db, "added member");

        db.update(FileId::new(b"library/Sharp/Time/Date.sharp"), Cow::Owned(date("").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(missing(&service), 1);
        assert_matches_full(&service, &db, "removed member");
    }

    /// Spec section 29: a call into a package's `.sharp` file has the effects of the body it runs, as `mago compile`,
    /// which checks each package's `.sharp` files as the project's, solves them. So `Writing.run`, which implements the
    /// pure `Audit.run`, is refused for the vendored `Writer.write`, which reads the clock, though the package's file
    /// reports nothing of its own. An edit of another file keeps the refusal, and analyzes neither the package's file
    /// nor `Writing` again.
    #[test]
    fn test_a_call_into_a_vendored_sharp_body_has_its_effects() {
        let writer = "namespace Tools;\n\nimport Acme.Chrono;\n\npublic class Writer\n{\n    public int write() => Chrono.now();\n}\n";
        let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
        let now = "<?php\nnamespace Acme\\Chrono;\nfunction now(): int { return time(); }\n";
        let audit =
            "namespace App;\n\nimport Tools.Writer;\n\npublic interface Audit\n{\n    void run(Writer writer);\n}\n";
        let writing = "namespace App;\n\nimport Tools.Writer;\n\npublic class Writing : Audit\n{\n    public void run(Writer writer) { writer.write(); }\n}\n";
        let note = |text: &str| {
            format!("namespace App;\n\npublic class Note\n{{\n    public string text() => \"{text}\";\n}}\n")
        };
        let note_id = FileId::new(b"src/Note.sharp");
        let mut db = make_database(vec![
            ("src/Audit.sharp", audit),
            ("src/Writing.sharp", writing),
            ("src/Note.sharp", note("a").as_str()),
            ("src/Clock.sharp", clock),
            ("src/Acme/Chrono/now.php", now),
        ]);
        db.add(File::new(
            Cow::Borrowed(&b"vendor/acme/tools/Tools/Writer.sharp"[..]),
            FileType::Vendored,
            None,
            Cow::Owned(writer.as_bytes().to_vec()),
        ));
        let refused = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.code.as_deref() == Some("incompatible-effects"))
                .map(|issue| issue.message.clone())
                .collect::<Vec<_>>()
        };
        let expected = [
            "`Writing.run` reaches `Writer.write`, which calls `Chrono.now` with the effect `Clock`, so the pure `Audit.run` cannot accept it.",
        ];

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(refused(&service), expected);

        db.update(note_id, Cow::Owned(note("b").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[note_id])).expect("Incremental analysis failed.");
        assert_eq!(refused(&service), expected);
        assert_eq!(service.analyzed_files, HashSet::from_iter([note_id]));
        assert_matches_full(&service, &db, "Note.text returns b");
    }

    /// A plain class that implements a PHP# interface keys its methods by their exact names, spec section 24, so an edit
    /// of `Room::syncedId` drops the uses its old body made, and spec section 5's too-wide warning, which reads the uses
    /// of every file, returns as a full run reports it, whether the edit changes the body or the signature.
    #[test]
    fn test_watch_an_edit_of_a_method_of_a_plain_class_with_exact_names_drops_the_uses_it_made() {
        let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n";
        let synced = "namespace App.Web;\n\ninternal interface Synced\n{\n    int? syncedId();\n}\n";
        let room = |returns: &str, body: &str| {
            format!(
                "<?php\n\nnamespace App\\Web;\n\nuse App\\Shop\\Cart;\n\nfinal class Room implements Synced\n{{\n    public function __construct(private Cart $cart) {{}}\n\n    #[\\Override]\n    public function syncedId(): {returns}\n    {{\n        return {body};\n    }}\n}}\n"
            )
        };
        let room_id = FileId::new(b"src/Web/Room.php");
        // The warning runs in a project, whose files the loader marks from its composer.json.
        let mut db = make_database(vec![]);
        for (name, contents) in [
            ("src/Shop/Cart.sharp", cart.to_owned()),
            ("src/Web/Synced.sharp", synced.to_owned()),
            ("src/Web/Room.php", room("?int", "$this->cart->total()")),
        ] {
            let mut file = File::new(
                Cow::Owned(name.as_bytes().to_vec()),
                FileType::Host,
                None,
                Cow::Owned(contents.into_bytes()),
            );
            file.is_project = true;
            db.add(file);
        }
        let too_wide = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
                .map(|issue| issue.message.clone())
                .collect::<Vec<_>>()
        };
        let unused = ["`Cart.total` is public, and nothing outside `Cart` uses it."];

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(too_wide(&service), Vec::<String>::new());

        for (returns, body, expected, context) in [
            ("?int", "1", &unused[..], "Room.syncedId's body stops calling Cart.total"),
            ("?int", "$this->cart->total()", &[][..], "Room.syncedId's body calls Cart.total again"),
            ("int", "1", &unused[..], "Room.syncedId's signature changes and it stops calling Cart.total"),
        ] {
            db.update(room_id, Cow::Owned(room(returns, body).into_bytes()));
            service.update_database(db.read_only());
            service.analyze_incremental(Some(&[room_id])).expect("Incremental analysis failed.");
            assert_eq!(too_wide(&service), expected, "{context}");
            assert_matches_full(&service, &db, context);
        }
    }

    /// Spec section 23: a library's function in PHP's root namespace has the namespace an `extern namespace` line gives
    /// it, so adding or deleting the declarations file that holds the line changes what a project file's
    /// `Foundation.abort(…)` names, though neither the project file nor the helpers changed.
    #[test]
    fn test_watch_an_extern_namespace_line_added_or_deleted_reaches_the_callers_of_its_function() {
        let helpers = "<?php\n\nfunction abort(int $code): int\n{\n    return $code;\n}\n";
        let application = "<?php\n\nnamespace Vendor\\Foundation;\n\nclass Application\n{\n}\n";
        let page = "namespace App;\n\nimport Vendor.Foundation;\n\npublic class Page\n{\n    public int missing() => Foundation.abort(404);\n}\n";
        let externs = "namespace App;\n\nimport Vendor.Foundation;\n\nextern namespace Foundation for abort;\n\nextern Foundation.abort uses none;\n";
        let externs_id = FileId::new(b"src/Externs.sharp");
        let mut db = make_database(vec![
            ("src/Page.sharp", page),
            ("vendor/laravel/Foundation/helpers.php", helpers),
            ("vendor/laravel/Foundation/Application.php", application),
        ]);
        let errors = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.level == mago_reporting::Level::Error).count()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_ne!(errors(&service), 0, "the class beside the helpers gives abort no namespace");

        db.add(File::new(
            Cow::Borrowed(&b"src/Externs.sharp"[..]),
            FileType::Host,
            None,
            Cow::Borrowed(externs.as_bytes()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), 0, "the line gives abort the namespace Vendor.Foundation");
        assert_eq!(
            service.analyzed_files,
            HashSet::from_iter([externs_id, FileId::new(b"src/Page.sharp")]),
            "the extern namespace line is added"
        );
        assert_matches_full(&service, &db, "the extern namespace line is added");

        db.delete(externs_id);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_ne!(errors(&service), 0, "abort loses its namespace again");
        assert_matches_full(&service, &db, "the extern namespace line is deleted");
    }

    /// Spec section 23: a class-like of a file's namespace wins over the default class-like of its short name, so
    /// declaring `App\Math` changes what `Math` means in each file of `App` that names it, and deleting it changes it
    /// back. The test database holds no standard library, so `Math` names no class without `App\Math`. Only the files
    /// that name `Math` are scanned and analyzed again.
    #[test]
    fn test_watch_a_class_that_wins_over_a_default_class_rechecks_the_files_that_name_it() {
        let page = "namespace App;\n\npublic class Page\n{\n    public int top() => Math.max(1, 2);\n}\n";
        let other = "namespace App;\n\npublic class Other\n{\n    public int one() => 1;\n}\n";
        let math = "namespace App;\n\npublic static class Math\n{\n    public static int max(int a, int b) => a;\n}\n";
        let (page_id, math_id) = (FileId::new(b"src/Page.sharp"), FileId::new(b"src/Math.sharp"));
        let mut db = make_database(vec![("src/Page.sharp", page), ("src/Other.sharp", other)]);
        let errors = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.level == mago_reporting::Level::Error).count()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(errors(&service), 1, "`Math` names no class");

        db.add(File::new(Cow::Borrowed(&b"src/Math.sharp"[..]), FileType::Host, None, Cow::Borrowed(math.as_bytes())));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), 0, "`Math` names `App.Math`");
        assert_eq!(service.analyzed_files, HashSet::from_iter([page_id, math_id]), "App.Math is declared");
        assert_matches_full(&service, &db, "App.Math is declared");

        db.delete(math_id);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), 1, "`Math` names no class again");
        assert_eq!(service.analyzed_files, HashSet::from_iter([page_id]), "App.Math is deleted");
        assert_matches_full(&service, &db, "App.Math is deleted");
    }

    /// Spec section 23: a project holds one `[Import]` of a PHP function, so two are refused in both files, and an edit
    /// that removes one drops the refusal from the other file too, as an analysis from scratch does, though that file
    /// is unchanged.
    #[test]
    fn test_watch_an_import_namesake_removed_from_another_file_drops_the_duplicate_error() {
        let words = "namespace App;\n\nimport Sharp.Interop.Import;\n\npublic static class Words\n{\n    [Import(\"strtoupper\")]\n    public static string upper(string text);\n}\n";
        let other = |contents: &str| {
            format!(
                "namespace App;\n\nimport Sharp.Interop.Import;\n\npublic static class Other\n{{\n    [Import(\"strlen\")]\n    public static int length(string text);\n{contents}}}\n"
            )
        };
        let imported = "\n    [Import(\"strtoupper\")]\n    public static string shout(string text);\n";
        let other_id = FileId::new(b"src/Other.sharp");
        let mut db = make_database(vec![("src/Words.sharp", words), ("src/Other.sharp", &other(imported))]);
        let duplicates = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.code.as_deref() == Some("duplicate-definition"))
                .count()
        };

        let mut service = make_library_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(duplicates(&service), 2, "both imports are refused");

        db.update(other_id, Cow::Owned(other("").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_matches_full_with(&service, &db, "the second import is removed", make_library_watch_service);
    }

    /// An edit keeps the class-likes that win over a default one as an analysis of the edited tree from scratch finds
    /// them: the standard library's, from its codex, and a project's polyfill of a built-in class, whose name the
    /// built-in keeps in the codebase.
    #[test]
    fn an_edit_keeps_the_namespace_classes_an_analysis_from_scratch_finds() {
        let mut library = make_library_watch_service(&make_library_database(vec![]));
        library.analyze().expect("The library's analysis failed.");
        let codex = Arc::new(library.library_codex(|issues| issues).expect("The library's codex failed."));
        let analyzed = |db: &Database<'_>| {
            let mut service = make_library_watch_service(db).with_library(Some(Arc::clone(&codex)));
            service.analyze().expect("Full analysis failed.");

            service
        };
        let page = "namespace App;\n\npublic class Page\n{\n    public int top() => 1;\n}\n";
        let polyfill = "<?php\n\nif (!class_exists('ValueError')) {\n    class ValueError extends Error {}\n}\n";
        let mut db = make_database(vec![("src/Page.sharp", page), ("src/polyfill.php", polyfill)]);
        let mut service = analyzed(&db);

        db.update(FileId::new(b"src/Page.sharp"), Cow::Owned(page.replace("=> 1", "=> 2").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        assert_eq!(service.namespace_classes, analyzed(&db).namespace_classes);
    }

    /// An extension member changes what a call of a member of its name means in any file, so adding or deleting one
    /// rechecks the files that call a member of that name, and no other.
    #[test]
    fn test_watch_an_extension_member_added_or_deleted_rechecks_the_files_that_call_its_name() {
        let boxed = "namespace App;\n\npublic class Box\n{\n    public int size() => 1;\n}\n";
        let usage = "namespace App;\n\npublic class Use\n{\n    public int run(Box box) => box.doubled();\n}\n";
        let other = "namespace App;\n\npublic class Other\n{\n    public int one() => 1;\n}\n";
        let without = "namespace App;\n\npublic static class Extras\n{\n    public static int one() => 1;\n}\n";
        let with = "namespace App;\n\npublic static class Extras\n{\n    public static int one() => 1;\n\n    extension(Box box)\n    {\n        public int doubled() => box.size() * 2;\n    }\n}\n";
        let (extras_id, use_id) = (FileId::new(b"src/Extras.sharp"), FileId::new(b"src/Use.sharp"));
        let mut db = make_database(vec![
            ("src/Box.sharp", boxed),
            ("src/Use.sharp", usage),
            ("src/Other.sharp", other),
            ("src/Extras.sharp", without),
        ]);
        let errors = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.level == mago_reporting::Level::Error).count()
        };
        let edit = |db: &mut Database<'_>, contents: &'static str| {
            db.update(extras_id, Cow::Borrowed(contents.as_bytes()));
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(errors(&service), 1, "Box has no member doubled");

        edit(&mut db, with);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), 0, "the extension gives Box doubled");
        assert_eq!(service.analyzed_files, HashSet::from_iter([extras_id, use_id]), "the extension is added");
        assert_matches_full(&service, &db, "the extension is added");

        edit(&mut db, without);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), 1, "Box has no member doubled again");
        assert_eq!(service.analyzed_files, HashSet::from_iter([extras_id, use_id]), "the extension is deleted");
        assert_matches_full(&service, &db, "the extension is deleted");
    }

    /// Spec section 11: a bound that names a type no file declares is the refused type only while the type is missing.
    /// Declaring it in another file gives the unchanged file's bound back, clears the type parameters it marked as
    /// named by a refused bound, and checks the type arguments against the bound again, and a write of the bound's
    /// get-only property against its accessors.
    #[test]
    fn test_watch_a_bound_whose_missing_type_is_declared_later_bounds_again() {
        let bounded = "namespace App;\n\npublic static class Bounded\n{\n    public static T held<T : Holder<TOther>, TOther>(T value, TOther other) => value;\n\n    public static Any? written() => Bounded.held<int, int>(1, 2);\n\n    public static void touch<TBox : Holder<int>>(readonly TBox box)\n    {\n        box.size = 1;\n    }\n}\n";
        let holder = "namespace App;\n\npublic interface Holder<TItem>\n{\n    int size { get; }\n}\n";
        let mut db = make_database(vec![
            ("src/Bounded.sharp", bounded),
            ("src/Other.sharp", "namespace App;\n\npublic class Other\n{\n}\n"),
        ]);
        let errors = |service: &IncrementalAnalysisService| {
            service
                .collect_all_issues()
                .iter()
                .filter(|issue| issue.level == mago_reporting::Level::Error)
                .map(|issue| issue.message.clone())
                .collect::<Vec<_>>()
        };
        let bounds = |service: &IncrementalAnalysisService| {
            let held =
                service.codebase.get_method(word(b"App\\Bounded"), word("held")).expect("Bounded.held is declared");
            let template = |name: &str| &held.template_types[&mago_word::word(name)];

            (
                template("T")
                    .constraint
                    .types
                    .iter()
                    .all(|atomic| matches!(atomic, mago_codex::ttype::atomic::TAtomic::Error)),
                template("TOther").named_by_refused_bound,
            )
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(errors(&service), ["Cannot find type `App.Holder`.", "Cannot find type `App.Holder`."]);
        assert_eq!(bounds(&service), (true, true), "the bound names a missing type");

        db.add(File::new(
            Cow::Borrowed(&b"src/Holder.sharp"[..]),
            FileType::Host,
            None,
            Cow::Borrowed(holder.as_bytes()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(
            errors(&service),
            [
                "Type argument `int` does not satisfy `Bounded.held<T, TOther>`'s `T`.",
                "`size` of `Holder` is get-only."
            ]
        );
        assert_eq!(bounds(&service), (false, false), "the bound is Holder<TOther> again");
        assert_eq!(
            service.analyzed_files,
            HashSet::from_iter([FileId::new(b"src/Holder.sharp"), FileId::new(b"src/Bounded.sharp")])
        );
        assert_matches_full(&service, &db, "Holder is declared");
    }

    /// Only a bound population refused for a missing type scans its file again once a file declares that type, so an
    /// edit of a class-like that an accepted bound names rechecks what its signature reaches alone.
    #[test]
    fn test_watch_an_edit_of_a_type_an_accepted_bound_names_stays_incremental() {
        let bounded = "namespace App;\n\npublic static class Bounded\n{\n    public static T held<T : Holder<int>>(T value) => value;\n}\n";
        let holder = |size: &str| {
            format!("namespace App;\n\npublic interface Holder<TItem>\n{{\n    int size() => {size};\n}}\n")
        };
        let holder_id = FileId::new(b"src/Holder.sharp");
        let mut db = make_database(vec![("src/Bounded.sharp", bounded), ("src/Holder.sharp", &holder("1"))]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.update(holder_id, Cow::Owned(holder("2").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[holder_id])).expect("Incremental analysis failed.");
        assert_eq!(service.analyzed_files, HashSet::from_iter([holder_id]), "only Holder's file is analyzed again");
        assert_matches_full(&service, &db, "Holder.size returns 2");

        // A bound the checker refuses stays refused once the type it names exists, so declaring that type stays
        // incremental: the file that names nothing of it is not analyzed again.
        let unioned = "namespace App;\n\npublic static class Unioned\n{\n    public static T held<T : Shelf|int>(T value) => value;\n}\n";
        let shelf = "namespace App;\n\npublic interface Shelf\n{\n}\n";
        let bounded_id = FileId::new(b"src/Bounded.sharp");
        let shelf_id = FileId::new(b"src/Shelf.sharp");
        let mut db = make_database(vec![("src/Unioned.sharp", unioned), ("src/Bounded.sharp", bounded)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");

        db.add(File::new(
            Cow::Borrowed(&b"src/Shelf.sharp"[..]),
            FileType::Host,
            None,
            Cow::Borrowed(shelf.as_bytes()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert!(service.analyzed_files.contains(&shelf_id), "{:?}", service.analyzed_files);
        assert!(!service.analyzed_files.contains(&bounded_id), "{:?}", service.analyzed_files);
        assert_matches_full(&service, &db, "Shelf is declared");
    }

    /// Spec section 11: the trait that holds a generic interface's default bodies takes the interface's type parameters,
    /// with their bounds as written, so a bound that names a missing type is refused in the trait too.
    #[test]
    fn test_a_default_bodies_trait_keeps_its_interfaces_refused_bound() {
        let shelved = "namespace App;\n\npublic interface Shelved<T : Holder<int>>\n{\n    int kind(T item) => 1;\n}\n";
        let db = make_database(vec![("src/Shelved.sharp", shelved)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");

        let defaults = service
            .codebase
            .get_class_like(mago_codex::defaults_trait_name(b"App\\Shelved"))
            .expect("Shelved's default bodies are a trait");
        let bound = &defaults.template_types[&mago_word::word("T")];
        assert!(
            bound.constraint.types.iter().all(|atomic| matches!(atomic, mago_codex::ttype::atomic::TAtomic::Error))
        );
    }

    /// Spec section 23: a root function an `extern namespace` line names takes the line's namespace once a file declares
    /// it, so a project file's `Foundation.abort(…)`, refused while no `abort` existed, compiles once the helpers file
    /// declares it, and is refused again once an edit of the helpers drops it, though the project file never changed.
    #[test]
    fn test_watch_a_root_function_an_extern_namespace_line_names_added_or_dropped_reaches_its_callers() {
        let application = "<?php\n\nnamespace Vendor\\Foundation;\n\nclass Application\n{\n}\n";
        let helpers = "<?php\n\nfunction abort(int $code): int\n{\n    return $code;\n}\n";
        let other = "<?php\n\nfunction report(int $code): int\n{\n    return $code;\n}\n";
        let page = "namespace App;\n\nimport Vendor.Foundation;\n\npublic class Page\n{\n    public int missing() => Foundation.abort(404);\n}\n";
        let externs = "namespace App;\n\nimport Vendor.Foundation;\n\nextern namespace Foundation for abort;\n\nextern Foundation.abort uses none;\n";
        let helpers_id = FileId::new(b"vendor/laravel/Foundation/helpers.php");
        let mut db = make_database(vec![
            ("src/Page.sharp", page),
            ("src/Externs.sharp", externs),
            ("vendor/laravel/Foundation/Application.php", application),
        ]);
        let errors = |service: &IncrementalAnalysisService| {
            service.collect_all_issues().iter().filter(|issue| issue.level == mago_reporting::Level::Error).count()
        };

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_ne!(errors(&service), 0, "no file declares abort");

        db.add(File::new(
            Cow::Borrowed(&b"vendor/laravel/Foundation/helpers.php"[..]),
            FileType::Host,
            None,
            Cow::Borrowed(helpers.as_bytes()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), 0, "the helpers declare the abort the line names");
        assert_matches_full(&service, &db, "the helpers are added");

        db.update(helpers_id, Cow::Borrowed(other.as_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_ne!(errors(&service), 0, "the helpers no longer declare abort");
        assert_matches_full(&service, &db, "abort is dropped from the helpers");
    }

    /// Parent changes return type making child's override incompatible.
    #[test]
    fn test_watch_parent_return_type_change_child_untouched() {
        let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Parent changes return type to int — child's override is now incompatible.
        let base_v2 = "<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent return type changed");

        // Revert parent — child should be compatible again.
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent reverted");
    }

    #[test]
    fn an_unchanged_caller_of_a_method_whose_return_type_changed_is_analyzed_again() {
        let label_v1 = "<?php\nclass Label {\n    public static function name(): string { return 'x'; }\n}\n";
        let caller = "<?php\nclass Caller {\n    public static function echo(): string { return Label::name(); }\n}\n";

        let mut db = make_database(vec![("src/Label.php", label_v1), ("src/Caller.php", caller)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        let label_v2 = "<?php\nclass Label {\n    public static function name(): int { return 1; }\n}\n";
        db.update(FileId::new(b"src/Label.php"), Cow::Owned(label_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "return type changed");
    }

    #[test]
    fn an_unchanged_caller_through_a_child_class_of_a_parent_method_whose_return_type_changed_is_analyzed_again() {
        let base_v1 = "<?php\nclass Base {\n    public function label(): string { return 'p'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n}\n";
        let caller =
            "<?php\nclass Caller {\n    public static function echo(): string { return (new Child())->label(); }\n}\n";

        let mut db =
            make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child), ("src/Caller.php", caller)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        let base_v2 = "<?php\nclass Base {\n    public function label(): int { return 1; }\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent return type changed");
    }

    /// Parent changes parameter type making child's override incompatible.
    #[test]
    fn test_watch_parent_param_type_change_child_untouched() {
        let base_v1 = "<?php\nclass Base {\n    public function process(int $x): void { echo $x; }\n}\n";
        let child =
            "<?php\nclass Child extends Base {\n    public function process(int $x): void { echo $x + 1; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Parent changes parameter type to string.
        let base_v2 = "<?php\nclass Base {\n    public function process(string $x): void { echo $x; }\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent param type changed");
    }

    /// Parent adds a new method — child's existing override should still work.
    #[test]
    fn test_watch_parent_adds_method_child_untouched() {
        let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Parent adds a new method.
        let base_v2 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n    public function extra(): void {}\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent added method");
    }

    /// Parent removes the method that child overrides.
    #[test]
    fn test_watch_parent_removes_overridden_method() {
        let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n    public function other(): void {}\n}\n";
        let child = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Parent removes the overridden method — child's #[Override] now has no parent method.
        let base_v2 = "<?php\nclass Base {\n    public function other(): void {}\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent removed overridden method");
    }

    /// Child changes return type to become incompatible with parent.
    #[test]
    fn test_watch_child_return_type_becomes_incompatible() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - compatible");

        // Child changes return type to float — now incompatible.
        let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child return type incompatible");

        // Child fixes return type — compatible again.
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child return type fixed");
    }

    /// Child adds #[Override] attribute — signature change.
    #[test]
    fn test_watch_child_adds_override_attribute() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - no Override");

        // Add #[Override].
        let child_v2 = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child added Override");
    }

    /// Child removes #[Override] attribute — signature change, should report missing-override.
    #[test]
    fn test_watch_child_removes_override_attribute() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - with Override");

        // Remove #[Override].
        let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child removed Override");
    }

    /// Body-only change in child class with diff=true.
    #[test]
    fn test_watch_body_change_in_child() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body-only change in child.
        let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): float { echo 'hi'; return 1.0; }\n    private function unused(): void {}\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body change in child");
    }

    /// Body-only change in parent class with diff=true.
    #[test]
    fn test_watch_body_change_in_parent() {
        let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body-only change in parent.
        let base_v2 = "<?php\nclass Base {\n    public function run(): string { return 'changed'; }\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body change in parent");
    }

    /// Body-only change in unrelated file with diff=true.
    #[test]
    fn test_watch_body_change_in_unrelated_file() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";
        let unrelated_v1 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hello'; }\n}\n";

        let mut db =
            make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/Unrelated.php", unrelated_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body-only change in unrelated file.
        let unrelated_v2 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hi'; }\n}\n";
        db.update(FileId::new(b"src/Unrelated.php"), Cow::Owned(unrelated_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body change in unrelated file");
    }

    /// After a body-only change in an unrelated file with diff=true, an editor's analysis of the unchanged `Child`
    /// reports what it reports after a full analysis, though the warm run skipped `Child`'s class.
    #[test]
    fn test_watch_one_file_analysis_after_a_body_change_in_an_unrelated_file() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";
        let unrelated_v1 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hello'; }\n}\n";
        let unrelated_v2 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hi'; }\n}\n";
        let child_file = FileId::new(b"src/Child.php");

        let mut db =
            make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/Unrelated.php", unrelated_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        db.update(FileId::new(b"src/Unrelated.php"), Cow::Owned(unrelated_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        let mut fresh = make_watch_service(&db);
        fresh.analyze().expect("Full analysis failed.");

        let full = fresh.analyze_file(child_file);
        assert!(!full.is_empty(), "Child's return type and unused method are reported");
        let (only_warm, only_full) = diff_issues(&service.analyze_file(child_file), &full);
        assert!(
            only_warm.is_empty() && only_full.is_empty(),
            "Only after the warm run: {only_warm:?}\n  Only after the full analysis: {only_full:?}"
        );
    }

    /// Add a method to one class in a multi-class file — other class's issues preserved.
    #[test]
    fn test_watch_add_method_multi_class_file() {
        let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
        let child_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'help'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add a method to Helper — signature change for Helper, Child untouched.
        let child_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'help'; }\n",
            "    public function extra(): void { echo []; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "added method to Helper");

        // Revert — should restore original issues exactly.
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "reverted Helper method addition");
    }

    /// Remove a method from a class.
    #[test]
    fn test_watch_remove_method_from_class() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function run(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "    private function alsoUnused(): void {}\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Remove alsoUnused method.
        let child_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function run(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "removed method");
    }

    /// Add a new private unused method.
    #[test]
    fn test_watch_add_unused_private_method() {
        let code_v1 = "<?php\nclass Foo {\n    public function bar(): void { echo 'bar'; }\n}\n";

        let mut db = make_database(vec![("src/Foo.php", code_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add an unused private method.
        let code_v2 = "<?php\nclass Foo {\n    public function bar(): void { echo 'bar'; }\n    private function secret(): void {}\n}\n";
        db.update(FileId::new(b"src/Foo.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "added unused private method");
    }

    /// A private method was called; caller is removed → method becomes unused.
    #[test]
    fn test_watch_method_becomes_unused_after_caller_removed() {
        let code_v1 = concat!(
            "<?php\n",
            "class Foo {\n",
            "    public function bar(): void { $this->helper(); }\n",
            "    private function helper(): void { echo 'help'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Foo.php", code_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - helper is used");

        // Remove the call to helper — it becomes unused.
        let code_v2 = concat!(
            "<?php\n",
            "class Foo {\n",
            "    public function bar(): void { echo 'no helper'; }\n",
            "    private function helper(): void { echo 'help'; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Foo.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "helper became unused");
    }

    /// A private method was unused; caller is added → method is now used.
    #[test]
    fn test_watch_method_becomes_used_after_caller_added() {
        let code_v1 = concat!(
            "<?php\n",
            "class Foo {\n",
            "    public function bar(): void { echo 'no helper'; }\n",
            "    private function helper(): void { echo 'help'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Foo.php", code_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - helper is unused");

        // Add a call to helper — it becomes used.
        let code_v2 = concat!(
            "<?php\n",
            "class Foo {\n",
            "    public function bar(): void { $this->helper(); }\n",
            "    private function helper(): void { echo 'help'; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Foo.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "helper became used");
    }

    /// An array callable names a method its class does not have yet; the class adds it.
    #[test]
    fn test_watch_array_callable_method_added_later() {
        let foo_v1 = "<?php\nfinal class Foo {}\n";
        let caller =
            "<?php\n/** @return list<string> */\nfunction callable_pair(): array { return [Foo::class, 'bar']; }\n";

        let mut db = make_database(vec![("src/Foo.php", foo_v1), ("src/caller.php", caller)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - Foo has no bar");

        let foo_v2 = "<?php\nfinal class Foo {\n    public static function bar(): void {}\n}\n";
        db.update(FileId::new(b"src/Foo.php"), Cow::Owned(foo_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "Foo added bar");

        let mut fresh = make_watch_service(&db);
        fresh.analyze().expect("Full analysis failed.");
        let bar = (word(b"foo"), word(b"bar"));
        assert_eq!(
            service.symbol_references().count_referencing_symbols(&bar, false),
            fresh.symbol_references().count_referencing_symbols(&bar, false),
            "incremental references to Foo::bar != full"
        );
    }

    /// Cross-file reference: function called from another file, that file removes the call.
    #[test]
    fn test_watch_cross_file_reference_removed() {
        let lib = "<?php\nfunction helper(): int { return 42; }\n";
        let caller_v1 = "<?php\nfunction main_fn(): int { return helper(); }\n";

        let mut db = make_database(vec![("src/lib.php", lib), ("src/caller.php", caller_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Caller stops calling helper.
        let caller_v2 = "<?php\nfunction main_fn(): int { return 99; }\n";
        db.update(FileId::new(b"src/caller.php"), Cow::Owned(caller_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "cross-file reference removed");
    }

    /// Cross-file reference: function was not called, another file adds a call.
    #[test]
    fn test_watch_cross_file_reference_added() {
        let lib = "<?php\nfunction helper(): int { return 42; }\n";
        let caller_v1 = "<?php\nfunction main_fn(): int { return 99; }\n";

        let mut db = make_database(vec![("src/lib.php", lib), ("src/caller.php", caller_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - no call");

        // Caller adds a call to helper.
        let caller_v2 = "<?php\nfunction main_fn(): int { return helper(); }\n";
        db.update(FileId::new(b"src/caller.php"), Cow::Owned(caller_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "cross-file reference added");
    }

    /// Parent class deleted — child's extends is now dangling.
    #[test]
    fn test_watch_parent_class_deleted() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Delete parent class file.
        db.delete(FileId::new(b"src/Base.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent deleted");
    }

    /// Child class deleted — parent should be unaffected.
    #[test]
    fn test_watch_child_class_deleted() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Delete child class file.
        db.delete(FileId::new(b"src/Child.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child deleted");
    }

    /// Parent class re-added after deletion.
    #[test]
    fn test_watch_parent_class_deleted_then_readded() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Delete parent.
        db.delete(FileId::new(b"src/Base.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent deleted");

        // Re-add parent.
        db.add(File::new(
            Cow::Owned(b"src/Base.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(base.as_bytes().to_vec()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent re-added");
    }

    /// File has two classes; change signature of one, other's issues preserved.
    #[test]
    fn test_watch_multi_class_file_one_class_signature_change() {
        let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
        let file_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class AnotherClass {\n",
            "    public function doStuff(): void { echo 'stuff'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change AnotherClass signature — Child issues must be preserved.
        let file_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class AnotherClass {\n",
            "    public function doStuff(): void { echo 'stuff'; }\n",
            "    public function newMethod(): void { echo []; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "one class changed in multi-class file");
    }

    /// File has two classes; change signature of one, then revert.
    #[test]
    fn test_watch_multi_class_file_change_and_revert() {
        let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
        let file_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'help'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change Helper.
        let file_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'help'; }\n",
            "    public function extra(): int { return 1; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "changed Helper");

        // Revert.
        db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "reverted multi-class file");
    }

    /// File has two classes; body-only change in one, other's issues preserved.
    #[test]
    fn test_watch_multi_class_file_body_only_change() {
        let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
        let file_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'help'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body-only change in Helper.
        let file_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'changed'; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body-only change in multi-class file");
    }

    /// A new child class is added in a new file extending an existing parent.
    #[test]
    fn test_watch_new_child_class_added() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - no child");

        // Add a new child class file with incompatible return type.
        let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n";
        db.add(File::new(
            Cow::Owned(b"src/Child.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(child.as_bytes().to_vec()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "new child class added");
    }

    /// An interface is implemented; then the implementation is removed.
    #[test]
    fn test_watch_interface_implementation_added_and_removed() {
        let iface = "<?php\ninterface Printable {\n    public function print(): string;\n}\n";
        let class_v1 = "<?php\nclass Printer {\n    public function print(): string { return 'hello'; }\n}\n";

        let mut db = make_database(vec![("src/Printable.php", iface), ("src/Printer.php", class_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - no implementation");

        // Add implements clause.
        let class_v2 =
            "<?php\nclass Printer implements Printable {\n    public function print(): string { return 'hello'; }\n}\n";
        db.update(FileId::new(b"src/Printer.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "added implements");

        // Remove implements clause.
        db.update(FileId::new(b"src/Printer.php"), Cow::Owned(class_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "removed implements");
    }

    /// Multiple sequential signature changes across different files.
    #[test]
    fn test_watch_sequential_changes_across_files() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";
        let user_code = "<?php\nfunction useChild(): string { return (new Child())->run(); }\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/user.php", user_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Cycle 1: Change base return type.
        db.update(
            FileId::new(b"src/Base.php"),
            Cow::Owned(b"<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "cycle 1: base changed");

        // Cycle 2: Change child return type to match new base.
        db.update(
            FileId::new(b"src/Child.php"),
            Cow::Owned(b"<?php\nclass Child extends Base {\n    public function run(): int { return 99; }\n    private function unused(): void {}\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "cycle 2: child matched base");

        // Cycle 3: Change user code.
        db.update(
            FileId::new(b"src/user.php"),
            Cow::Owned(b"<?php\nfunction useChild(): int { return (new Child())->run() + 1; }\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "cycle 3: user code changed");
    }

    /// An edit that removes a class from a file, with its parent unchanged, leaves no Inherits edge from that class.
    #[test]
    fn test_watch_a_class_removed_from_a_file_leaves_no_inherits_edge() {
        let base = "<?php\nclass Base {}\n";
        let child = "<?php\nclass Child extends Base {}\nclass Other {}\n";
        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        let inherits_from_child = |service: &IncrementalAnalysisService| {
            service.native_symbol_references.cascade_edges().any(|edge| {
                matches!(edge, mago_codex::reference::CascadeEdge::Inherits { class, .. } if class == mago_word::word("child"))
            })
        };
        assert!(inherits_from_child(&service), "the first analysis records the edge");

        db.update(FileId::new(b"src/Child.php"), Cow::Owned(b"<?php\nclass Other {}\n".to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");

        assert!(!inherits_from_child(&service), "the removed class keeps an Inherits edge");
    }

    /// Alternating body and signature changes in the same file.
    #[test]
    fn test_watch_alternating_body_and_signature_changes() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body change.
        let child_body = "<?php\nclass Child extends Base {\n    public function run(): float { echo 'x'; return 1.0; }\n    private function unused(): void {}\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_body.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body change");

        // Signature change.
        let child_sig = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): float { echo 'x'; return 1.0; }\n    private function unused(): void {}\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_sig.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "signature change");

        // Another body change.
        let child_body2 = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): float { echo 'y'; return 2.0; }\n    private function unused(): void {}\n}\n";
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_body2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "another body change");

        // Revert to original.
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "reverted to original");
    }

    /// Three-level inheritance chain: grandparent, parent, child.
    #[test]
    fn test_watch_three_level_inheritance() {
        let grandparent = "<?php\nclass GrandParent_ {\n    public function run(): string { return 'gp'; }\n}\n";
        let parent =
            "<?php\nclass Parent_ extends GrandParent_ {\n    public function run(): string { return 'parent'; }\n}\n";
        let child = "<?php\nclass Child extends Parent_ {\n    public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![
            ("src/GrandParent.php", grandparent),
            ("src/Parent.php", parent),
            ("src/Child.php", child),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change grandparent return type — should cascade to parent and child.
        db.update(
            FileId::new(b"src/GrandParent.php"),
            Cow::Owned(b"<?php\nclass GrandParent_ {\n    public function run(): int { return 42; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "grandparent changed");

        // Fix parent to match.
        db.update(
            FileId::new(b"src/Parent.php"),
            Cow::Owned(
                b"<?php\nclass Parent_ extends GrandParent_ {\n    public function run(): int { return 1; }\n}\n"
                    .to_vec(),
            ),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent fixed");

        // Fix child to match.
        db.update(
            FileId::new(b"src/Child.php"),
            Cow::Owned(
                b"<?php\nclass Child extends Parent_ {\n    public function run(): int { return 2; }\n}\n".to_vec(),
            ),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child fixed");
    }

    /// Delete and re-add a file with different content.
    #[test]
    fn test_watch_delete_and_readd_different_content() {
        let a = "<?php\nfunction helper(): int { return 42; }\n";
        let b = "<?php\nfunction caller(): int { return helper(); }\n";

        let mut db = make_database(vec![("src/a.php", a), ("src/b.php", b)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Delete a.php.
        db.delete(FileId::new(b"src/a.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "a.php deleted");

        // Re-add a.php with different content.
        db.add(File::new(
            Cow::Owned(b"src/a.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(b"<?php\nfunction helper(): string { return 'oops'; }\n".to_vec()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "a.php re-added with different content");
    }

    /// File with only a class (no standalone functions) — body change.
    #[test]
    fn test_watch_class_only_file_body_change() {
        let code_v1 = concat!(
            "<?php\n",
            "class Service {\n",
            "    public function handle(): void { echo 'v1'; }\n",
            "    private function log(): void { echo 'log'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Service.php", code_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body change that doesn't affect signature.
        let code_v2 = concat!(
            "<?php\n",
            "class Service {\n",
            "    public function handle(): void { echo 'v2'; $this->log(); }\n",
            "    private function log(): void { echo 'log'; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Service.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body change — log now used");

        // Remove the call again — log becomes unused.
        db.update(FileId::new(b"src/Service.php"), Cow::Owned(code_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "reverted — log unused again");
    }

    /// Multiple inheritance hierarchies in different files; change in one hierarchy
    /// must not affect the other.
    #[test]
    fn test_watch_independent_hierarchies() {
        let animal_base = "<?php\nclass Animal {\n    public function speak(): string { return 'generic'; }\n}\n";
        let dog = "<?php\nclass Dog extends Animal {\n    public function speak(): string { return 'woof'; }\n}\n";
        let vehicle_base = "<?php\nclass Vehicle {\n    public function speed(): int { return 0; }\n}\n";
        let car = "<?php\nclass Car extends Vehicle {\n    public function speed(): float { return 60.0; }\n}\n";

        let mut db = make_database(vec![
            ("src/Animal.php", animal_base),
            ("src/Dog.php", dog),
            ("src/Vehicle.php", vehicle_base),
            ("src/Car.php", car),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change Animal hierarchy — Vehicle hierarchy must be unaffected.
        db.update(
            FileId::new(b"src/Animal.php"),
            Cow::Owned(b"<?php\nclass Animal {\n    public function speak(): int { return 42; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "animal hierarchy changed");

        // Change Vehicle hierarchy — Animal hierarchy must be unaffected.
        db.update(
            FileId::new(b"src/Vehicle.php"),
            Cow::Owned(b"<?php\nclass Vehicle {\n    public function speed(): string { return 'fast'; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "vehicle hierarchy changed");
    }

    /// Rapid edits to a file with multiple classes — stress test.
    #[test]
    fn test_watch_rapid_edits_multi_class_stress() {
        let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
        let file_original = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'help'; }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_original)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        let edits = [
            // Body change in Helper.
            concat!(
                "<?php\n",
                "class Child extends Base {\n",
                "    public function process(): float { return 1.0; }\n",
                "    private function unused(): void {}\n",
                "}\n",
                "\n",
                "class Helper {\n",
                "    public function help(): void { echo 'changed'; }\n",
                "}\n",
            ),
            // Signature change in Helper (add method).
            concat!(
                "<?php\n",
                "class Child extends Base {\n",
                "    public function process(): float { return 1.0; }\n",
                "    private function unused(): void {}\n",
                "}\n",
                "\n",
                "class Helper {\n",
                "    public function help(): void { echo 'changed'; }\n",
                "    public function extra(): int { return 1; }\n",
                "}\n",
            ),
            // Signature change in Child (add Override).
            concat!(
                "<?php\n",
                "class Child extends Base {\n",
                "    #[\\Override] public function process(): float { return 1.0; }\n",
                "    private function unused(): void {}\n",
                "}\n",
                "\n",
                "class Helper {\n",
                "    public function help(): void { echo 'changed'; }\n",
                "    public function extra(): int { return 1; }\n",
                "}\n",
            ),
            // Remove unused method from Child.
            concat!(
                "<?php\n",
                "class Child extends Base {\n",
                "    #[\\Override] public function process(): float { return 1.0; }\n",
                "}\n",
                "\n",
                "class Helper {\n",
                "    public function help(): void { echo 'changed'; }\n",
                "    public function extra(): int { return 1; }\n",
                "}\n",
            ),
            // Remove extra from Helper.
            concat!(
                "<?php\n",
                "class Child extends Base {\n",
                "    #[\\Override] public function process(): float { return 1.0; }\n",
                "}\n",
                "\n",
                "class Helper {\n",
                "    public function help(): void { echo 'changed'; }\n",
                "}\n",
            ),
        ];

        for (i, edit) in edits.iter().enumerate() {
            db.update(FileId::new(b"src/Classes.php"), Cow::Owned(edit.as_bytes().to_vec()));
            service.update_database(db.read_only());
            service.analyze_incremental(None).expect("Incremental failed.");
            assert_matches_full(&service, &db, &format!("rapid edit {}", i + 1));
        }

        // Revert to original.
        db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_original.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "reverted to original");
    }

    /// Trait usage: class uses a trait, trait method changes.
    #[test]
    fn test_watch_trait_method_change() {
        let trait_v1 = "<?php\ntrait Greeter {\n    public function greet(): string { return 'hello'; }\n}\n";
        let class_code = "<?php\nclass MyClass {\n    use Greeter;\n    public function run(): string { return $this->greet(); }\n}\n";

        let mut db = make_database(vec![("src/Greeter.php", trait_v1), ("src/MyClass.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change trait method return type.
        let trait_v2 = "<?php\ntrait Greeter {\n    public function greet(): int { return 42; }\n}\n";
        db.update(FileId::new(b"src/Greeter.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "trait method return type changed");
    }

    /// Abstract class with concrete child — abstract method signature changes.
    #[test]
    fn test_watch_abstract_method_signature_change() {
        let abstract_v1 = "<?php\nabstract class Shape {\n    abstract public function area(): float;\n}\n";
        let concrete = "<?php\nclass Circle extends Shape {\n    public function area(): float { return 3.14; }\n}\n";

        let mut db = make_database(vec![("src/Shape.php", abstract_v1), ("src/Circle.php", concrete)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change abstract method return type to int — Circle's implementation is now incompatible.
        let abstract_v2 = "<?php\nabstract class Shape {\n    abstract public function area(): int;\n}\n";
        db.update(FileId::new(b"src/Shape.php"), Cow::Owned(abstract_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "abstract method return type changed");

        // Revert abstract method.
        db.update(FileId::new(b"src/Shape.php"), Cow::Owned(abstract_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "abstract method reverted");
    }

    /// Enum with methods — method signature change in enum.
    #[test]
    fn test_watch_enum_method_change() {
        let enum_v1 = concat!(
            "<?php\n",
            "enum Color: string {\n",
            "    case Red = 'red';\n",
            "    case Blue = 'blue';\n",
            "    public function label(): string { return $this->value; }\n",
            "}\n",
        );
        let user_code = "<?php\nfunction getLabel(): string { return Color::Red->label(); }\n";

        let mut db = make_database(vec![("src/Color.php", enum_v1), ("src/user.php", user_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add a new case to enum.
        let enum_v2 = concat!(
            "<?php\n",
            "enum Color: string {\n",
            "    case Red = 'red';\n",
            "    case Blue = 'blue';\n",
            "    case Green = 'green';\n",
            "    public function label(): string { return $this->value; }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Color.php"), Cow::Owned(enum_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "enum case added");
    }

    /// Simultaneous changes to parent and child in the same cycle.
    #[test]
    fn test_watch_parent_and_child_change_simultaneously() {
        let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Both change at the same time.
        let base_v2 = "<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n";
        let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): int { return 99; }\n    private function unused(): void {}\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "both parent and child changed");
    }

    /// Move a class from one file to another (delete from old, add to new).
    #[test]
    fn test_watch_move_class_between_files() {
        let file_a_v1 = concat!(
            "<?php\n",
            "class Foo {\n",
            "    public function bar(): string { return 'foo'; }\n",
            "}\n",
            "class Helper {\n",
            "    public function help(): void { echo (new Foo())->bar(); }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/a.php", file_a_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - both in a.php");

        // Move Foo to b.php.
        let file_a_v2 = "<?php\nclass Helper {\n    public function help(): void { echo (new Foo())->bar(); }\n}\n";
        let file_b = "<?php\nclass Foo {\n    public function bar(): string { return 'foo'; }\n}\n";
        db.update(FileId::new(b"src/a.php"), Cow::Owned(file_a_v2.as_bytes().to_vec()));
        db.add(File::new(
            Cow::Owned(b"src/b.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(file_b.as_bytes().to_vec()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "Foo moved to b.php");
    }

    /// Change a class from non-abstract to abstract.
    #[test]
    fn test_watch_class_becomes_abstract() {
        let class_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let user = "<?php\nfunction make(): Base { return new Base(); }\n";

        let mut db = make_database(vec![("src/Base.php", class_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - concrete class");

        // Make it abstract.
        let class_v2 = "<?php\nabstract class Base {\n    abstract public function run(): string;\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "class became abstract");
    }

    /// Property type changes in parent, child inherits.
    #[test]
    fn test_watch_property_type_change_in_parent() {
        let base_v1 = "<?php\nclass Base {\n    public string $name = 'default';\n    public function getName(): string { return $this->name; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function greet(): string { return 'Hello ' . $this->name; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change property type.
        let base_v2 = "<?php\nclass Base {\n    public int $name = 42;\n    public function getName(): int { return $this->name; }\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent property type changed");
    }

    /// Multiple files with issues; edit one, all others' issues must survive.
    #[test]
    fn test_watch_many_files_with_issues_edit_one() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child1 = "<?php\nclass Child1 extends Base {\n    public function run(): float { return 1.0; }\n}\n";
        let child2 = "<?php\nclass Child2 extends Base {\n    public function run(): int { return 42; }\n}\n";
        let child3 = "<?php\nclass Child3 extends Base {\n    public function run(): bool { return true; }\n}\n";

        let mut db = make_database(vec![
            ("src/Base.php", base),
            ("src/Child1.php", child1),
            ("src/Child2.php", child2),
            ("src/Child3.php", child3),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Edit only Child1 (body change) — Child2 and Child3 issues must persist.
        db.update(
            FileId::new(b"src/Child1.php"),
            Cow::Owned(
                b"<?php\nclass Child1 extends Base {\n    public function run(): float { echo 'x'; return 1.0; }\n}\n"
                    .to_vec(),
            ),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "edit Child1 body");

        // Edit only Child2 (signature change) — Child1 and Child3 issues must persist.
        db.update(
            FileId::new(b"src/Child2.php"),
            Cow::Owned(
                b"<?php\nclass Child2 extends Base {\n    #[\\Override] public function run(): int { return 42; }\n}\n"
                    .to_vec(),
            ),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "edit Child2 signature");
    }

    /// Trait used by two classes. Trait method return type changes — both users must be re-checked.
    #[test]
    fn test_watch_trait_used_by_multiple_classes() {
        let trait_v1 = "<?php\ntrait Logger {\n    public function log(): string { return 'log'; }\n}\n";
        let class_a =
            "<?php\nclass A {\n    use Logger;\n    public function run(): string { return $this->log(); }\n}\n";
        let class_b =
            "<?php\nclass B {\n    use Logger;\n    public function exec(): string { return $this->log(); }\n}\n";

        let mut db = make_database(vec![("src/Logger.php", trait_v1), ("src/A.php", class_a), ("src/B.php", class_b)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change trait method return type.
        let trait_v2 = "<?php\ntrait Logger {\n    public function log(): int { return 42; }\n}\n";
        db.update(FileId::new(b"src/Logger.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "trait return type changed");
    }

    /// Trait adds a new method — classes using the trait should see it.
    #[test]
    fn test_watch_trait_adds_method() {
        let trait_v1 = "<?php\ntrait Greet {\n    public function hello(): string { return 'hi'; }\n}\n";
        let class_code =
            "<?php\nclass MyClass {\n    use Greet;\n    public function run(): string { return $this->hello(); }\n}\n";

        let mut db = make_database(vec![("src/Greet.php", trait_v1), ("src/MyClass.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add a method to trait.
        let trait_v2 = "<?php\ntrait Greet {\n    public function hello(): string { return 'hi'; }\n    public function goodbye(): int { return 0; }\n}\n";
        db.update(FileId::new(b"src/Greet.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "trait added method");
    }

    /// Trait removes a method that a class calls.
    #[test]
    fn test_watch_trait_removes_method_used_by_class() {
        let trait_v1 = "<?php\ntrait Helper {\n    public function assist(): string { return 'help'; }\n    public function other(): void {}\n}\n";
        let class_code = "<?php\nclass Worker {\n    use Helper;\n    public function work(): string { return $this->assist(); }\n}\n";

        let mut db = make_database(vec![("src/Helper.php", trait_v1), ("src/Worker.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Remove assist method from trait.
        let trait_v2 = "<?php\ntrait Helper {\n    public function other(): void {}\n}\n";
        db.update(FileId::new(b"src/Helper.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "trait method removed");
    }

    /// Interface method signature changes — implementor becomes incompatible.
    #[test]
    fn test_watch_interface_method_signature_change() {
        let iface_v1 = "<?php\ninterface Renderable {\n    public function render(): string;\n}\n";
        let class_code =
            "<?php\nclass Page implements Renderable {\n    public function render(): string { return '<html>'; }\n}\n";

        let mut db = make_database(vec![("src/Renderable.php", iface_v1), ("src/Page.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Interface changes return type.
        let iface_v2 = "<?php\ninterface Renderable {\n    public function render(): int;\n}\n";
        db.update(FileId::new(b"src/Renderable.php"), Cow::Owned(iface_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "interface return type changed");

        // Revert.
        db.update(FileId::new(b"src/Renderable.php"), Cow::Owned(iface_v1.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "interface reverted");
    }

    /// Interface adds a new required method — implementor now missing it.
    #[test]
    fn test_watch_interface_adds_required_method() {
        let iface_v1 = "<?php\ninterface Cacheable {\n    public function getKey(): string;\n}\n";
        let class_code =
            "<?php\nclass Item implements Cacheable {\n    public function getKey(): string { return 'item'; }\n}\n";

        let mut db = make_database(vec![("src/Cacheable.php", iface_v1), ("src/Item.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add required method to interface.
        let iface_v2 = "<?php\ninterface Cacheable {\n    public function getKey(): string;\n    public function getTtl(): int;\n}\n";
        db.update(FileId::new(b"src/Cacheable.php"), Cow::Owned(iface_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "interface added method");
    }

    /// Multiple interfaces — class implements two, one changes.
    #[test]
    fn test_watch_class_implements_multiple_interfaces_one_changes() {
        let iface_a = "<?php\ninterface Readable {\n    public function read(): string;\n}\n";
        let iface_b = "<?php\ninterface Writable {\n    public function write(string $data): void;\n}\n";
        let class_code = concat!(
            "<?php\n",
            "class File implements Readable, Writable {\n",
            "    public function read(): string { return 'data'; }\n",
            "    public function write(string $data): void { echo $data; }\n",
            "}\n",
        );

        let mut db = make_database(vec![
            ("src/Readable.php", iface_a),
            ("src/Writable.php", iface_b),
            ("src/File.php", class_code),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change Writable interface.
        let iface_b_v2 = "<?php\ninterface Writable {\n    public function write(string $data): int;\n}\n";
        db.update(FileId::new(b"src/Writable.php"), Cow::Owned(iface_b_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "one of two interfaces changed");
    }

    /// Parent constructor changes — child calling parent::__construct should be re-checked.
    #[test]
    fn test_watch_parent_constructor_changes() {
        let parent_v1 = "<?php\nclass Base {\n    public function __construct(public string $name) {}\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function __construct() { parent::__construct('default'); }\n}\n";

        let mut db = make_database(vec![("src/Base.php", parent_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Parent adds required parameter.
        let parent_v2 =
            "<?php\nclass Base {\n    public function __construct(public string $name, public int $age) {}\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(parent_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent constructor added param");
    }

    /// Constructor promotion — property type changes via constructor.
    #[test]
    fn test_watch_constructor_promoted_property_type_change() {
        let class_v1 = "<?php\nclass Config {\n    public function __construct(public string $value) {}\n    public function get(): string { return $this->value; }\n}\n";
        let user = "<?php\nfunction useConfig(): string { return (new Config('x'))->get(); }\n";

        let mut db = make_database(vec![("src/Config.php", class_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change promoted property type.
        let class_v2 = "<?php\nclass Config {\n    public function __construct(public int $value) {}\n    public function get(): int { return $this->value; }\n}\n";
        db.update(FileId::new(b"src/Config.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "promoted property type changed");
    }

    /// Class constant value/type changes.
    #[test]
    fn test_watch_class_constant_type_change() {
        let class_v1 = "<?php\nclass Settings {\n    public const string VERSION = '1.0';\n    public function getVersion(): string { return self::VERSION; }\n}\n";
        let user = "<?php\nfunction printVersion(): void { echo Settings::VERSION; }\n";

        let mut db = make_database(vec![("src/Settings.php", class_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change constant type.
        let class_v2 = "<?php\nclass Settings {\n    public const int VERSION = 2;\n    public function getVersion(): int { return self::VERSION; }\n}\n";
        db.update(FileId::new(b"src/Settings.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "constant type changed");
    }

    /// Enum case added/removed.
    #[test]
    fn test_watch_enum_case_added_removed() {
        let enum_v1 = "<?php\nenum Status: string {\n    case Active = 'active';\n    case Inactive = 'inactive';\n}\n";
        let user = "<?php\nfunction getStatus(): Status { return Status::Active; }\n";

        let mut db = make_database(vec![("src/Status.php", enum_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add a case.
        let enum_v2 = "<?php\nenum Status: string {\n    case Active = 'active';\n    case Inactive = 'inactive';\n    case Pending = 'pending';\n}\n";
        db.update(FileId::new(b"src/Status.php"), Cow::Owned(enum_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "enum case added");

        // Remove a case.
        let enum_v3 = "<?php\nenum Status: string {\n    case Active = 'active';\n}\n";
        db.update(FileId::new(b"src/Status.php"), Cow::Owned(enum_v3.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "enum cases removed");
    }

    /// File with multiple functions — one changes signature, other's issues preserved.
    #[test]
    fn test_watch_multi_function_file_one_changes() {
        let file_v1 = concat!(
            "<?php\n",
            "function alpha(): int { return 'not_int'; }\n",
            "function beta(): string { return 42; }\n",
        );

        let mut db = make_database(vec![("src/funcs.php", file_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - both have issues");

        // Change alpha's signature — beta's issues must persist.
        let file_v2 = concat!(
            "<?php\n",
            "function alpha(): string { return 'now_correct'; }\n",
            "function beta(): string { return 42; }\n",
        );
        db.update(FileId::new(b"src/funcs.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "alpha changed, beta preserved");
    }

    /// Mixed functions and classes in the same file.
    #[test]
    fn test_watch_mixed_functions_and_classes() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let file_v1 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function run(): float { return 1.0; }\n",
            "}\n",
            "function standalone(): int { return 'oops'; }\n",
        );

        let mut db = make_database(vec![("src/Base.php", base), ("src/mixed.php", file_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change standalone function signature.
        let file_v2 = concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function run(): float { return 1.0; }\n",
            "}\n",
            "function standalone(): string { return 'fixed'; }\n",
        );
        db.update(FileId::new(b"src/mixed.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "function changed, class issues preserved");
    }

    /// Method visibility changes from public to private.
    #[test]
    fn test_watch_method_visibility_change() {
        let class_v1 = "<?php\nclass Service {\n    public function doWork(): void { echo 'work'; }\n}\n";
        let user = "<?php\nfunction callService(): void { (new Service())->doWork(); }\n";

        let mut db = make_database(vec![("src/Service.php", class_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - public");

        // Make method private.
        let class_v2 = "<?php\nclass Service {\n    private function doWork(): void { echo 'work'; }\n}\n";
        db.update(FileId::new(b"src/Service.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "method became private");
    }

    /// Class becomes final — existing child should error.
    #[test]
    fn test_watch_class_becomes_final() {
        let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - non-final");

        // Make base final.
        let base_v2 = "<?php\nfinal class Base {\n    public function run(): string { return 'ok'; }\n}\n";
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "base became final");
    }

    /// Method becomes static.
    #[test]
    fn test_watch_method_becomes_static() {
        let class_v1 = "<?php\nclass Math {\n    public function add(int $a, int $b): int { return $a + $b; }\n}\n";
        let user = "<?php\nfunction calc(): int { return (new Math())->add(1, 2); }\n";

        let mut db = make_database(vec![("src/Math.php", class_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Make method static.
        let class_v2 =
            "<?php\nclass Math {\n    public static function add(int $a, int $b): int { return $a + $b; }\n}\n";
        db.update(FileId::new(b"src/Math.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "method became static");
    }

    /// Four-level inheritance: change at top cascades all the way down.
    #[test]
    fn test_watch_four_level_inheritance_cascade() {
        let l1 = "<?php\nclass L1 {\n    public function method(): string { return 'l1'; }\n}\n";
        let l2 = "<?php\nclass L2 extends L1 {\n    public function method(): string { return 'l2'; }\n}\n";
        let l3 = "<?php\nclass L3 extends L2 {\n    public function method(): string { return 'l3'; }\n}\n";
        let l4 = "<?php\nclass L4 extends L3 {\n    public function method(): string { return 'l4'; }\n}\n";

        let mut db =
            make_database(vec![("src/L1.php", l1), ("src/L2.php", l2), ("src/L3.php", l3), ("src/L4.php", l4)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change L1 return type.
        db.update(
            FileId::new(b"src/L1.php"),
            Cow::Owned(b"<?php\nclass L1 {\n    public function method(): int { return 1; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "L1 return type changed — cascade to L2/L3/L4");
    }

    /// Diamond pattern: class implements two interfaces with same method, interface changes.
    #[test]
    fn test_watch_diamond_interfaces() {
        let iface_a = "<?php\ninterface A {\n    public function process(): string;\n}\n";
        let iface_b = "<?php\ninterface B {\n    public function process(): string;\n}\n";
        let class_code =
            "<?php\nclass Impl implements A, B {\n    public function process(): string { return 'ok'; }\n}\n";

        let mut db = make_database(vec![("src/A.php", iface_a), ("src/B.php", iface_b), ("src/Impl.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change interface A return type — now class is incompatible with A.
        db.update(
            FileId::new(b"src/A.php"),
            Cow::Owned(b"<?php\ninterface A {\n    public function process(): int;\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "interface A changed in diamond");
    }

    /// Class extends parent AND implements interface — both change.
    #[test]
    fn test_watch_class_with_parent_and_interface_both_change() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'base'; }\n}\n";
        let iface = "<?php\ninterface HasId {\n    public function getId(): int;\n}\n";
        let class_code = concat!(
            "<?php\n",
            "class Entity extends Base implements HasId {\n",
            "    public function run(): string { return 'entity'; }\n",
            "    public function getId(): int { return 1; }\n",
            "}\n",
        );

        let mut db =
            make_database(vec![("src/Base.php", base), ("src/HasId.php", iface), ("src/Entity.php", class_code)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Both parent and interface change simultaneously.
        db.update(
            FileId::new(b"src/Base.php"),
            Cow::Owned(b"<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n".to_vec()),
        );
        db.update(
            FileId::new(b"src/HasId.php"),
            Cow::Owned(b"<?php\ninterface HasId {\n    public function getId(): string;\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent and interface both changed");
    }

    /// One parent, many children. Parent changes — all children must be re-checked.
    #[test]
    fn test_watch_one_parent_many_children() {
        let base = "<?php\nclass Base {\n    public function method(): string { return 'base'; }\n}\n";
        let c1 = "<?php\nclass C1 extends Base {\n    public function method(): string { return 'c1'; }\n}\n";
        let c2 = "<?php\nclass C2 extends Base {\n    public function method(): string { return 'c2'; }\n}\n";
        let c3 = "<?php\nclass C3 extends Base {\n    public function method(): string { return 'c3'; }\n}\n";

        let mut db =
            make_database(vec![("src/Base.php", base), ("src/C1.php", c1), ("src/C2.php", c2), ("src/C3.php", c3)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Parent changes return type — all children become incompatible.
        db.update(
            FileId::new(b"src/Base.php"),
            Cow::Owned(b"<?php\nclass Base {\n    public function method(): int { return 1; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent changed — all children affected");
    }

    /// Two files with only functions. One function's return type changes.
    #[test]
    fn test_watch_standalone_function_return_type_cascade() {
        let lib = "<?php\nfunction helper(): int { return 42; }\n";
        let caller = "<?php\nfunction caller(): int { return helper() + 1; }\n";

        let mut db = make_database(vec![("src/lib.php", lib), ("src/caller.php", caller)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Change helper return type.
        db.update(
            FileId::new(b"src/lib.php"),
            Cow::Owned(b"<?php\nfunction helper(): string { return 'nope'; }\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "function return type changed");

        // Revert.
        db.update(FileId::new(b"src/lib.php"), Cow::Owned(lib.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "function reverted");
    }

    /// A class named only in a parameter's type changes its template's bound.
    #[test]
    fn test_watch_type_hinted_class_signature_change_reanalyzes_the_hinting_file() {
        let a = "<?php\nnamespace Lib;\n\nclass A\n{\n    /** @param B<int> $b */\n    public function f(B $b): void {}\n}\n";
        let mut db = make_database(vec![
            ("src/A.php", a),
            ("src/B.php", "<?php\nnamespace Lib;\n\n/** @template T */\nclass B\n{\n}\n"),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        db.update(
            FileId::new(b"src/B.php"),
            Cow::Owned(b"<?php\nnamespace Lib;\n\n/** @template T of string */\nclass B\n{\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "the type-hinted class's template now takes only strings");
    }

    /// A class named only in a parameter's type is deleted, then added back.
    #[test]
    fn test_watch_type_hinted_class_deleted_reports_it_missing_in_the_hinting_file() {
        let mut db = make_database(vec![
            ("src/A.php", "<?php\nnamespace Lib;\n\nclass A\n{\n    public function f(?B $b = null): void {}\n}\n"),
            ("src/B.php", "<?php\nnamespace Lib;\n\nclass B\n{\n}\n"),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        db.delete(FileId::new(b"src/B.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "the type-hinted class was deleted");

        db.add(File::new(
            Cow::Owned(b"src/B.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(b"<?php\nnamespace Lib;\n\nclass B\n{\n}\n".to_vec()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "the type-hinted class was added back");
    }

    /// A class-like that is renamed or deleted is read again by the files that name it alone: one whose signature names
    /// it, one whose class extends it, and one whose body makes it. A file that never names it keeps its analysis, and
    /// every file reports what a full analysis reports.
    #[test]
    fn test_watch_a_removed_class_analyzes_again_only_the_files_that_name_it() {
        let class = |name: &str| format!("<?php\nnamespace Lib;\n\nclass {name}\n{{\n}}\n");
        let hint = "<?php\nnamespace Lib;\n\nclass Hint\n{\n    public function f(?A $a = null): void {}\n}\n";
        let child = "<?php\nnamespace Lib;\n\nclass Child extends A\n{\n}\n";
        let make = "<?php\nnamespace Lib;\n\nfunction make(): object\n{\n    return new A();\n}\n";
        let other = "<?php\nnamespace Lib;\n\nclass Other\n{\n    public function g(): int { return 1; }\n}\n";
        let mut db = make_database(vec![
            ("src/A.php", class("A").as_str()),
            ("src/Hint.php", hint),
            ("src/Child.php", child),
            ("src/make.php", make),
            ("src/Other.php", other),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        let [a, hint, child, make] =
            ["src/A.php", "src/Hint.php", "src/Child.php", "src/make.php"].map(|name| FileId::new(name.as_bytes()));

        db.update(a, Cow::Owned(class("Renamed").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(service.analyzed_files, HashSet::from_iter([a, hint, child, make]), "the class was renamed");
        assert_matches_full(&service, &db, "the class was renamed");

        db.update(a, Cow::Owned(class("A").into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "the class was named back");

        db.delete(a);
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(service.analyzed_files, HashSet::from_iter([hint, child, make]), "the class was deleted");
        assert_matches_full(&service, &db, "the class was deleted");
    }

    /// Every recorded reference names a class-like or function by the lowercase name its declaration has, however
    /// the code wrote it, because the warm path finds changes by the declaration's name. Only a global constant
    /// keeps its case, as its declaration does.
    #[test]
    fn test_references_name_class_likes_and_functions_by_their_lowercase_names() {
        let declarations = "<?php\nnamespace App;\n\n#[\\Attribute]\nclass Marker {}\n\nclass Item\n{\n    public const KIND = 1;\n}\n\nclass BaseBox {}\n\ninterface Sized {}\n\nfunction helper(): int { return 1; }\n\nconst Limit = 3;\n";
        let user = "<?php\nnamespace App;\n\n#[MARKER]\nconst Size = 2;\n\nenum Mode\n{\n    #[MARKER]\n    case On;\n}\n\n#[MARKER]\nfinal class Box extends BASEBOX implements SIZED\n{\n    #[MARKER]\n    public const Shape = 1;\n\n    #[MARKER]\n    public ITEM $item;\n\n    public function __construct(#[MARKER] ITEM $item)\n    {\n        $this->item = $item;\n    }\n\n    /**\n     * @param list<ITEM> $items\n     * @param ITEM::KIND $kind\n     */\n    #[MARKER]\n    public function fill(array $items, int $kind, ?MISSING $missing = null): ITEM\n    {\n        return $items[0] ?? new ITEM();\n    }\n\n    public function size(): int\n    {\n        return HELPER() + Limit + ITEM::KIND + strlen(ITEM::class);\n    }\n}\n";
        let sharp = "namespace App;\n\nclass Report\n{\n    public static string kind()\n    {\n        return typeof(Item);\n    }\n}\n";
        let db = make_database(vec![
            ("src/declarations.php", declarations),
            ("src/user.php", user),
            ("src/report.sharp", sharp),
        ]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Analysis failed.");

        let codebase = &service.codebase;
        let mut written_case = Vec::new();
        service.native_symbol_references.for_each_reference(|origin, target, kind| {
            let names_a_constant = target.1.is_empty() && codebase.constants.contains_key(&target.0);
            if !names_a_constant && target.0 != mago_word::ascii_lowercase_word(target.0.as_bytes()) {
                written_case.push(format!("{origin:?} -> {target:?} ({kind:?})"));
            }
        });

        assert!(written_case.is_empty(), "references keep the written case:\n{}", written_case.join("\n"));
    }

    /// Create a class, add a child in another cycle, then modify parent, then delete child.
    #[test]
    fn test_watch_lifecycle_create_inherit_modify_delete() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial — base only");

        // Add a child.
        let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function secret(): void {}\n}\n";
        db.add(File::new(
            Cow::Owned(b"src/Child.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(child.as_bytes().to_vec()),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child added");

        // Modify parent return type.
        db.update(
            FileId::new(b"src/Base.php"),
            Cow::Owned(b"<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent modified after child added");

        // Delete child.
        db.delete(FileId::new(b"src/Child.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child deleted");

        // Revert parent.
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(base.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "parent reverted after child deleted");
    }

    /// Back-to-back file additions then deletion of all at once.
    #[test]
    fn test_watch_add_multiple_files_then_delete_all() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";

        let mut db = make_database(vec![("src/Base.php", base)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Add three children at once.
        for name in ["src/A.php", "src/B.php", "src/C.php"] {
            let content = format!(
                "<?php\nclass {} extends Base {{\n    public function run(): float {{ return 1.0; }}\n}}\n",
                &name[4..5]
            );
            db.add(File::new(
                Cow::Owned(name.as_bytes().to_vec()),
                FileType::Host,
                None,
                Cow::Owned(content.into_bytes()),
            ));
        }
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "three children added");

        // Delete all three at once.
        for name in ["src/A.php", "src/B.php", "src/C.php"] {
            db.delete(FileId::new(name.as_bytes()));
        }
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "all children deleted");
    }

    /// Swap class between two files (move A→B and B→A simultaneously).
    #[test]
    fn test_watch_swap_classes_between_files() {
        let file_a_v1 = "<?php\nclass Alpha {\n    public function name(): string { return 'alpha'; }\n}\n";
        let file_b_v1 = "<?php\nclass Beta {\n    public function name(): string { return 'beta'; }\n}\n";
        let user = "<?php\nfunction test(): string { return (new Alpha())->name() . (new Beta())->name(); }\n";

        let mut db = make_database(vec![("src/a.php", file_a_v1), ("src/b.php", file_b_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Swap: Alpha goes to b.php, Beta goes to a.php.
        let file_a_v2 = "<?php\nclass Beta {\n    public function name(): string { return 'beta'; }\n}\n";
        let file_b_v2 = "<?php\nclass Alpha {\n    public function name(): string { return 'alpha'; }\n}\n";
        db.update(FileId::new(b"src/a.php"), Cow::Owned(file_a_v2.as_bytes().to_vec()));
        db.update(FileId::new(b"src/b.php"), Cow::Owned(file_b_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "classes swapped between files");
    }

    /// Rename a class (old class disappears, new class appears in same file).
    #[test]
    fn test_watch_rename_class() {
        let file_v1 = "<?php\nclass OldName {\n    public function run(): string { return 'ok'; }\n}\n";
        let user = "<?php\nfunction test(): string { return (new OldName())->run(); }\n";

        let mut db = make_database(vec![("src/class.php", file_v1), ("src/user.php", user)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Rename class.
        let file_v2 = "<?php\nclass NewName {\n    public function run(): string { return 'ok'; }\n}\n";
        db.update(FileId::new(b"src/class.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "class renamed");
    }

    /// Rapid alternation: delete, re-add, modify, revert over multiple cycles.
    #[test]
    fn test_watch_chaotic_lifecycle() {
        let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
        let child_original = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

        let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_original)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Delete child.
        db.delete(FileId::new(b"src/Child.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child deleted");

        // Re-add child with different content.
        db.add(File::new(
            Cow::Owned(b"src/Child.php".to_vec()),
            FileType::Host,
            None,
            Cow::Owned(
                b"<?php\nclass Child extends Base {\n    public function run(): string { return 'compatible'; }\n}\n"
                    .to_vec(),
            ),
        ));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child re-added compatible");

        // Modify child to be incompatible again.
        db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_original.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "child made incompatible again");

        // Modify base at the same time as child.
        db.update(
            FileId::new(b"src/Base.php"),
            Cow::Owned(b"<?php\nclass Base {\n    public function run(): float { return 0.5; }\n}\n".to_vec()),
        );
        db.update(
            FileId::new(b"src/Child.php"),
            Cow::Owned(
                b"<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n".to_vec(),
            ),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "both changed to be compatible");
    }

    /// Body-only change in a file with a closure whose parameter references another class.
    /// Reproduces a bug where closure/arrow function type references were never populated
    /// in the targeted incremental path, leaving TReference::Symbol entries unresolved.
    #[test]
    fn test_watch_body_change_closure_with_typed_param() {
        let exception_class = "<?php\nclass MyException extends \\Exception {\n    public function getDetails(): string { return 'details'; }\n}\n";
        let service_v1 = concat!(
            "<?php\nclass Service {\n",
            "    public function run(): void {\n",
            "        $handler = function(MyException $e): string {\n",
            "            return $e->getDetails();\n",
            "        };\n",
            "    }\n",
            "}\n",
        );

        let mut db = make_database(vec![("src/MyException.php", exception_class), ("src/Service.php", service_v1)]);
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial");

        // Body-only change: modify the closure body but keep the signature identical.
        let service_v2 = concat!(
            "<?php\nclass Service {\n",
            "    public function run(): void {\n",
            "        $handler = function(MyException $e): string {\n",
            "            return $e->getDetails() . ' extra';\n",
            "        };\n",
            "    }\n",
            "}\n",
        );
        db.update(FileId::new(b"src/Service.php"), Cow::Owned(service_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "body change in closure with typed param");
    }

    fn make_db_with_types(files: Vec<(&[u8], FileType, &[u8])>) -> Database<'static> {
        let config = DatabaseConfiguration {
            workspace: Cow::Owned(Path::new("/test").to_path_buf()),
            paths: vec![Cow::Borrowed(b"src")],
            includes: vec![],
            patches: vec![],
            excludes: vec![],
            extensions: vec![Cow::Borrowed(b"php")],
            glob: mago_database::GlobSettings::default(),
        };
        let mut db = Database::new(config);
        for (name, file_type, contents) in files {
            db.add(File::new(Cow::Owned(name.to_vec()), file_type, None, Cow::Owned(contents.to_vec())));
        }
        db
    }

    /// After a patch changes its declared return type, host classes that override
    /// the patched method must be re-analyzed against the new type.
    #[test]
    fn test_watch_patch_return_type_change_propagates_to_host() {
        let vendor = b"<?php\nclass VendorBase {\n    public function compute(): mixed {}\n}\n";
        let patch_v1 = b"<?php\nclass VendorBase {\n    public function compute(): string {}\n}\n";
        let host =
            b"<?php\nclass MyImpl extends VendorBase {\n    public function compute(): string { return 'hello'; }\n}\n";

        let mut db = make_db_with_types(vec![
            (b"vendor/VendorBase.php", FileType::Vendored, vendor),
            (b"patches/VendorBase.php", FileType::Patch, patch_v1),
            (b"src/MyImpl.php", FileType::Host, host),
            (b"src/Other.php", FileType::Host, b"<?php\nfunction other(): int { return 1; }\n"),
        ]);
        let rechecked = HashSet::from_iter([FileId::new(b"src/MyImpl.php")]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - patches declare string return");

        // Patch changes declared return type from string to int — child's string override is now incompatible.
        let patch_v2 = "<?php\nclass VendorBase {\n    public function compute(): int {}\n}\n";
        db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        {
            let mut fresh = make_watch_service(&db);
            let full = fresh.analyze().expect("Full analysis failed.");
            assert!(!full.issues.is_empty(), "Expected at least one issue after patch changes return type to int");
        }
        assert_eq!(service.analyzed_files, rechecked, "patch changed return type to int");
        assert_matches_full(&service, &db, "patch changed return type to int");

        // Revert patch.
        db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v1.to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(service.analyzed_files, rechecked, "patch reverted to string");
        assert_matches_full(&service, &db, "patch reverted to string");
    }

    /// Same scenario but the patch only changes its PHPDoc return annotation, not the PHP return
    /// type hint. The file-signature differ would see no change (signature_hash unchanged), so the
    /// patch-change fix must inject the patched symbols into diff.get_changed() to trigger cascade.
    #[test]
    fn test_watch_patch_phpdoc_only_change_propagates_to_host() {
        let vendor = b"<?php\nclass VendorBase {\n    public function compute(): mixed {}\n}\n";
        let patch_v1 =
            b"<?php\nclass VendorBase {\n    /** @return string */\n    public function compute(): mixed {}\n}\n";
        let host =
            b"<?php\nclass MyImpl extends VendorBase {\n    public function compute(): string { return 'hello'; }\n}\n";

        let mut db = make_db_with_types(vec![
            (b"vendor/VendorBase.php", FileType::Vendored, vendor),
            (b"patches/VendorBase.php", FileType::Patch, patch_v1),
            (b"src/MyImpl.php", FileType::Host, host),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - patch phpdoc says string");

        // Change only the PHPDoc annotation — PHP return hint stays mixed.
        let patch_v2 =
            "<?php\nclass VendorBase {\n    /** @return int */\n    public function compute(): mixed {}\n}\n";
        db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        {
            let mut fresh = make_watch_service(&db);
            let full = fresh.analyze().expect("Full analysis failed.");
            assert!(!full.issues.is_empty(), "Expected at least one issue after patch PHPDoc changes to @return int");
        }
        assert_matches_full(&service, &db, "patch phpdoc changed to int");

        // Revert.
        db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v1.to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "patch phpdoc reverted to string");
    }

    /// Deleting a patch must revert the refinements it folded into the vendor baseline. The patch
    /// changes `compute()`'s return type to `int`, which makes the host's `return $v->compute()`
    /// (declared `string`) an error. Once the patch file is gone the vendor's `string` is restored
    /// and the error must clear — a stale patched type would keep it.
    #[test]
    fn test_watch_patch_deleted_reverts_to_vendor() {
        let vendor = b"<?php\nclass VendorBase {\n    public function compute(): string { return ''; }\n}\n";
        let patch = b"<?php\nclass VendorBase {\n    public function compute(): int {}\n}\n";
        let host = b"<?php\nclass MyImpl {\n    public function run(VendorBase $v): string {\n        return $v->compute();\n    }\n}\n";

        let mut db = make_db_with_types(vec![
            (b"vendor/VendorBase.php", FileType::Vendored, vendor),
            (b"patches/VendorBase.php", FileType::Patch, patch),
            (b"src/MyImpl.php", FileType::Host, host),
            (b"src/Other.php", FileType::Host, b"<?php\nfunction other(): int { return 1; }\n"),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        {
            let mut fresh = make_watch_service(&db);
            let full = fresh.analyze().expect("Full analysis failed.");
            assert!(!full.issues.is_empty(), "Expected a return-type error while the patch makes compute() return int");
        }
        assert_matches_full(
            &service,
            &db,
            "initial - patch makes compute() return int, host returning it as string is an error",
        );

        // Delete the patch — compute() reverts to the vendor's `string`, so the host is correct again.
        db.delete(FileId::new(b"patches/VendorBase.php"));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(service.analyzed_files, HashSet::from_iter([FileId::new(b"src/MyImpl.php")]));
        assert_matches_full(&service, &db, "patch deleted, return-type error must clear");
    }

    /// Mirrors the user's play directory: Base (vendor) → Child extends Base (vendor, no method)
    /// → patch refines Child with @return bool → Borked extends Child returning 123 (host).
    /// Changing the patch's @return bool to @return int must clear the type-mismatch error.
    #[test]
    fn test_watch_patch_application_on_intermediate_class() {
        let vendor = b"<?php\nclass Base {\n    /** @return mixed */\n    public function does_it() { return 4; }\n}\nclass Child extends Base {\n}\n";
        let patch_v1 =
            b"<?php\nclass Child extends Base {\n    /** @return bool */\n    abstract public function does_it();\n}\n";
        let host = b"<?php\nclass Borked extends Child {\n    public function does_it() { return 123; }\n}\n";

        let mut db = make_db_with_types(vec![
            (b"vendor/vendor.php", FileType::Vendored, vendor),
            (b"patches/patches.php", FileType::Patch, patch_v1),
            (b"src/Borked.php", FileType::Host, host),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - patch says @return bool, 123 is an error");

        // Patch changes @return bool to @return int — Borked returning 123 is now compatible.
        let patch_v2 =
            "<?php\nclass Child extends Base {\n    /** @return int */\n    abstract public function does_it();\n}\n";
        db.update(FileId::new(b"patches/patches.php"), Cow::Owned(patch_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "patch phpdoc changed to @return int, type-mismatch should clear");

        // Revert.
        db.update(FileId::new(b"patches/patches.php"), Cow::Owned(patch_v1.to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "patch reverted to @return bool, error should return");
    }

    /// When a vendor file is updated to remove a method that a patch overrides, the patch
    /// is now introducing a method that does not exist in the vendor and must be flagged.
    #[test]
    fn test_watch_vendor_removes_method_patch_becomes_new_method() {
        let vendor_v1 = b"<?php\nclass VendorClass {\n    public function existing(): void {}\n    public function willDisappear(): void {}\n}\n";
        let patch =
            b"<?php\nclass VendorClass {\n    public function willDisappear(): string { return 'patched'; }\n}\n";

        let mut db = make_db_with_types(vec![
            (b"vendor/VendorClass.php", FileType::Vendored, vendor_v1),
            (b"patches/VendorClass.php", FileType::Patch, patch),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - patch overrides existing vendor method, no error");

        // Vendor removes the method — patch now introduces a brand-new method and must be flagged.
        let vendor_v2 = "<?php\nclass VendorClass {\n    public function existing(): void {}\n}\n";
        db.update(FileId::new(b"vendor/VendorClass.php"), Cow::Owned(vendor_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        {
            let mut fresh = make_watch_service(&db);
            let full = fresh.analyze().expect("Full analysis failed.");
            assert!(
                !full.issues.is_empty(),
                "Expected patch-introduces-new-method issue after vendor removes the method"
            );
        }
        assert_matches_full(&service, &db, "vendor removed method, patch must be flagged");

        // Revert vendor — patch is patching an existing method again, no error.
        db.update(FileId::new(b"vendor/VendorClass.php"), Cow::Owned(vendor_v1.to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "vendor reverted, patch-introduces-new-method clears");
    }

    /// Same as the class-method case but for a free function: vendor removes a function that
    /// the patch targets, so the patch is now introducing a function that does not exist.
    #[test]
    fn test_watch_vendor_removes_function_patch_becomes_orphan() {
        let vendor_v1 =
            b"<?php\nfunction vendor_existing(): void {}\nfunction vendor_will_disappear(): string { return 'hi'; }\n";
        let patch = b"<?php\n/** @return non-empty-string */\nfunction vendor_will_disappear(): string {}\n";

        let mut db = make_db_with_types(vec![
            (b"vendor/funcs.php", FileType::Vendored, vendor_v1),
            (b"patches/funcs.php", FileType::Patch, patch),
        ]);

        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_matches_full(&service, &db, "initial - patch overrides existing vendor function, no error");

        // Vendor removes the function — patch is now an orphan and must be flagged.
        let vendor_v2 = "<?php\nfunction vendor_existing(): void {}\n";
        db.update(FileId::new(b"vendor/funcs.php"), Cow::Owned(vendor_v2.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        {
            let mut fresh = make_watch_service(&db);
            let full = fresh.analyze().expect("Full analysis failed.");
            assert!(!full.issues.is_empty(), "Expected orphan-patch-function issue after vendor removes the function");
        }
        assert_matches_full(&service, &db, "vendor removed function, patch must be flagged as orphan");

        // Revert vendor — patch targets an existing function again, no error.
        db.update(FileId::new(b"vendor/funcs.php"), Cow::Owned(vendor_v1.to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, "vendor reverted, orphan-patch-function clears");
    }

    /// A patch whose parameter names do not line up with the original would apply its refined
    /// types to the wrong parameters by position. That can signal a wrong parameter order or a
    /// patch drifting out of sync with the vendor, so the patch is skipped and the mismatch is
    /// reported rather than misapplied silently.
    #[test]
    fn test_watch_patch_parameter_name_mismatch_is_rejected() {
        let vendor = b"<?php\nfunction vendor_fn(string $a, int $b): void {}\n";
        // The patch renames the first parameter, so position 1 no longer matches by name.
        let patch =
            b"<?php\n/** @param non-empty-string $renamed */\nfunction vendor_fn(string $renamed, int $b): void {}\n";

        let db = make_db_with_types(vec![
            (b"vendor/funcs.php", FileType::Vendored, vendor),
            (b"patches/funcs.php", FileType::Patch, patch),
        ]);

        let mut service = make_watch_service(&db);
        let result = service.analyze().expect("Initial analysis failed.");
        assert!(
            result.issues.iter().any(|i| i.code.as_deref() == Some("patch-function-parameter-name-mismatch")),
            "Expected a parameter-name-mismatch diagnostic, got: {:?}",
            result.issues.iter().map(|i| i.code.clone()).collect::<Vec<_>>()
        );
    }

    /// A framework model whose interface and trait take type arguments, as Eloquent's `Model` does, under a PHP# base
    /// class that several PHP# subclasses of one shape extend. Each edit of the base class's members fills the
    /// subclasses again, and after each one every class-like holds what a full analysis gives it, the type arguments
    /// it passes up and the methods it inherits included, and each analysis reports what a full one does, on one thread
    /// and on many.
    #[test]
    fn test_watch_base_class_edits_give_each_subclass_of_a_generic_model_the_full_analysis() {
        const MODEL: &[u8] = b"<?php\nnamespace Framework;\n\n/**\n * @template TKey of array-key\n * @template TValue\n */\ninterface Arrayable\n{\n    /** @return array<TKey, TValue> */\n    public function toArray(): array;\n}\n\n/**\n * @template TKey of array-key\n * @template TItem\n */\nclass Collection\n{\n    /** @param array<TKey, TItem> $items */\n    public function __construct(public array $items = []) {}\n}\n\n/** @template TCollection of Collection */\ntrait HasCollection\n{\n    /**\n     * @param array<array-key, static> $models\n     * @return TCollection\n     */\n    public function newCollection(array $models = []): Collection\n    {\n        return new Collection($models);\n    }\n}\n\n/** @implements Arrayable<string, mixed> */\nabstract class Model implements Arrayable\n{\n    /** @use HasCollection<Collection<int, static>> */\n    use HasCollection;\n\n    /** @return array<string, mixed> */\n    public function toArray(): array\n    {\n        return [];\n    }\n\n    /** @param array<string, mixed> $attributes */\n    public function fill(array $attributes): static\n    {\n        return $this;\n    }\n}\n";
        let base = |version: usize| {
            format!(
                "namespace App.Shop;\n\nimport Framework.Model;\n\npublic abstract class Record : Model\n{{\n    public int version{version}() => {version};\n}}\n"
            )
        };
        let subclass = |name: &str| format!("namespace App.Shop;\n\npublic class {name} : Record\n{{\n}}\n");
        let names = ["Order", "Line", "Refund", "Invoice", "Payment", "Shipment"];
        let files: Vec<(String, FileType, Vec<u8>)> =
            std::iter::once(("vendor/framework/Model.php".to_owned(), FileType::Vendored, MODEL.to_vec()))
                .chain(std::iter::once(("src/App/Shop/Record.sharp".to_owned(), FileType::Host, base(1).into_bytes())))
                .chain(
                    names.iter().map(|name| {
                        (format!("src/App/Shop/{name}.sharp"), FileType::Host, subclass(name).into_bytes())
                    }),
                )
                .collect();
        let record = FileId::new(b"src/App/Shop/Record.sharp");

        for threads in [1, 8] {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("the pool builds").install(|| {
                let mut db = make_db_with_types(
                    files.iter().map(|(name, kind, code)| (name.as_bytes(), *kind, code.as_slice())).collect(),
                );
                let mut service = make_watch_service(&db);
                service.analyze().expect("Initial analysis failed.");
                assert_matches_full(&service, &db, &format!("{threads} threads, before an edit"));

                for version in 2..=6 {
                    db.update(record, Cow::Owned(base(version).into_bytes()));
                    service.update_database(db.read_only());
                    service.analyze_incremental(Some(&[record])).expect("Incremental analysis failed.");
                    assert_matches_full(&service, &db, &format!("{threads} threads, edit {version}"));
                    let mut fresh = make_watch_service(&db);
                    fresh.analyze().expect("Full analysis failed.");
                    for name in names.iter().chain(&["Record"]) {
                        let key = mago_word::word(format!("App\\Shop\\{name}").as_bytes());
                        assert!(
                            service.codebase().class_likes.get(&key) == fresh.codebase().class_likes.get(&key),
                            "{threads} threads, edit {version}: `{name}` differs from a full analysis"
                        );
                    }
                }
            });
        }
    }
}
