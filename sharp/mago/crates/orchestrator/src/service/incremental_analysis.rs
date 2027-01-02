use std::any::Any;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::JoinHandle;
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
use mago_analyzer::effects::groups::SolvedGroups;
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
use mago_analyzer::reach::Walked;
use mago_analyzer::reach::walk_other_tests;
use mago_analyzer::reach::walk_tests;
use mago_analyzer::settings::Settings;
use mago_analyzer::sharp_calls::is_gone_from_sharp;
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
use mago_codex::metadata::derived::DerivedMaps;
use mago_codex::metadata::r#extern::ExternMetadata;
use mago_codex::metadata::r#extern::ExternNamespaceMetadata;
use mago_codex::metadata::r#extern::extern_namespace_classes;
use mago_codex::metadata::module::BindingMetadata;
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
use mago_database::markup::is_sharp_name;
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
use mago_semantics::refuse_sharp_issues;
use mago_sharp_bridge::unit;
#[cfg(not(target_arch = "wasm32"))]
use mago_sharp_lean::Reach;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Node;
use mago_syntax::cst::built_in_generic_arity;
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
use crate::threads;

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
    /// What every compile reads of the file's signature, when the codebase holds one, so an edit decodes the signature of
    /// no file it leaves as it is.
    declarations: Option<FileDeclarations>,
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
    /// that analysis ran every method of it. An incremental analysis that asks a file by method gives it none, and the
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

/// The declarations of a file's signature, as one hash and by their names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct FileDeclarations {
    /// As [`unit::declarations_hash`] gives it.
    hash: [u8; 16],
    /// The name of each top-level declaration, in the order the file declares them.
    names: Vec<Word>,
}

impl FileDeclarations {
    fn of(signature: &FileSignature) -> Self {
        Self {
            hash: unit::declarations_hash(signature),
            names: signature.ast_nodes.iter().map(|node| node.name).collect(),
        }
    }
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
pub(crate) fn summaries_blob(summaries: &[EffectSummary]) -> Vec<u8> {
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

/// The methods of a file a recheck passes over, each by its class and key, and the ones it asks.
struct AskedMethods {
    asked: Vec<(Word, Word)>,
    passed_over: Vec<(Word, Word)>,
}

/// The methods of the file `file_id`, named `name`, that a change to the symbols `changed`, which `readers` read,
/// leaves to ask again, when it declares one class and some of its methods read none of them. The file runs whole when
/// its own code reads a changed symbol, or its class's declaration or a symbol its class inherits from changed. A
/// method among `invalid`, the symbols the change reaches through others, is asked too. The constructor, and each method
/// `previous` shows it calls, run with every ask, since the class's initialization is checked across them.
fn asked_methods(
    file_id: FileId,
    name: Word,
    codebase: &CodebaseMetadata,
    changed: &HashSet<SymbolIdentifier>,
    invalid: &HashSet<SymbolIdentifier>,
    readers: &HashSet<ReferenceOrigin>,
    previous: &SymbolReferences,
) -> Option<AskedMethods> {
    let [class] = codebase.get_file_signature(&file_id)?.ast_nodes.as_slice() else {
        return None;
    };
    // A class another file declares too is checked against that file's declaration, and runs whole.
    let inherits = if codebase.stands_alone(class.name) {
        codebase.class_like_row(class.name).filter(|row| row.file_id == file_id)?;
        None
    } else {
        Some(codebase.get_class_like(class.name).filter(|metadata| metadata.span.file_id == file_id)?)
    };
    let own = codebase.class_key(class.name);
    let inherited = |symbol: Word| {
        let key = codebase.class_key(symbol);
        key == own
            || inherits.is_some_and(|metadata| {
                metadata.all_parent_classes.contains(&key)
                    || metadata.all_parent_interfaces.contains(&key)
                    || metadata.used_traits.contains(&key)
            })
    };
    if readers.contains(&ReferenceOrigin::File(name)) || changed.iter().any(|(symbol, _)| inherited(*symbol)) {
        return None;
    }

    let constructor = mago_word::word("__construct");
    let mut methods = AskedMethods { asked: Vec::new(), passed_over: Vec::new() };
    for child in &class.children {
        let key = member_key(codebase, class.name, child);
        if codebase.get_method_by_id(&MethodIdentifier::new(class.name, key)).is_none() {
            continue;
        }
        let constructed = key == constructor
            || previous
                .referrers_of(&(class.name, key))
                .any(|origin| origin == ReferenceOrigin::Symbol((class.name, constructor)));
        if constructed
            || invalid.contains(&(class.name, key))
            || readers.contains(&ReferenceOrigin::Symbol((class.name, key)))
        {
            methods.asked.push((class.name, key));
        } else {
            methods.passed_over.push((class.name, key));
        }
    }

    (!methods.passed_over.is_empty()).then_some(methods)
}

/// What one file's analysis read from the codebase.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct AnalysisReads {
    /// The sets the file's own analysis read whole, each with the answer it got from the codebase that analysis read.
    listings: StableMap<Listing, u64>,
    /// What the extension callbacks read while Mago analyzed it.
    extension: ExtensionReads,
    /// The names its analysis asked the modules about, so a binding that answers one of them analyzes it again.
    bindings: BTreeSet<mago_word::Word>,
}

/// What [`IncrementalAnalysisService::persist`] encodes into the [`STATE`] blob of its tree and
/// [`IncrementalAnalysisService::restore`] decodes: the state the last analysis left, so a later run's
/// [`IncrementalAnalysisService::analyze_incremental`] rechecks only what changed since, as watch mode's does. Each part
/// borrows the service's when it encodes, and is owned when it decodes.
#[derive(serde::Serialize, serde::Deserialize)]
struct Persisted<'state> {
    pass_reads: Cow<'state, ExtensionReads>,
    codebase_issues: Cow<'state, IssueCollection>,
    lifecycle_issues: Cow<'state, IssueCollection>,
    before_issues: Cow<'state, IssueCollection>,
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
    /// Each file whose bodies changed since the walk the [`WALKED_TESTS`] blob holds.
    changed_since_walk: Vec<FileId>,
    /// The name of the analysis whose reached files the [`REACHED_FILES`] tree holds, when the tree holds them.
    reached_files: Option<[u8; 32]>,
    /// The name of the reach one compile's laws phase made each law check of the [`CHECKED_LAWS`] blob over, when one
    /// did.
    checked_laws: Option<[u8; 32]>,
    /// The key of the extension hosts the analysis ran with, when it ran with them over no analysis without them, so
    /// only a service with those hosts takes it.
    hosted_alone: Option<Cow<'state, [u8]>>,
}

/// The reference graphs of the state the last analysis left, which [`IncrementalAnalysisService::persist`] encodes into
/// the [`REFERENCES`] blob of its tree.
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

/// The name of the blob of an analysis's tree that holds the codebase without the parts the tree's other blobs hold,
/// what no file owns and no copy of a codebase shares, as the derived maps and the standard library's constants. It
/// holds no key, because the [`STATE`] blob of its tree does, so a run that changes only a file's state finds it held
/// under its content's ID, and writes none of it.
const REST: &[u8] = b"rest";

/// The name in the analysis tree of the tree of the codebase's [`DerivedMaps`], a blob for each.
const MAPS: &[u8] = b"maps";

/// The name of the blob of an analysis's tree that holds its [`ReferenceGraphs`].
const REFERENCES: &[u8] = b"references";

/// The name of the tree of an analysis's tree that names the blob of each file's effect summaries, by that blob's ID, so
/// the store keeps each blob a file's state names.
const EFFECT_SUMMARIES: &[u8] = b"effect-summaries";

/// The name of the blob of an analysis's tree that holds the effects solve over the analysis named by the state's
/// `effects`.
const EFFECTS: &[u8] = b"effects";

/// The name of the blob of an analysis's tree that holds each effects group's answer the last solve made, by all that
/// decides it, which the next solve takes, whatever analysis it answers.
const EFFECT_GROUPS: &[u8] = b"effect-groups";

/// The name of the blob of an analysis's tree that holds the law reach over the analysis named by the state's `reach`.
const REACH: &[u8] = b"reach";

/// The name of the blob of an analysis's tree that holds the findings of the too-wide members and the unused classes
/// over the analysis named by the state's `use_findings`.
const USE_FINDINGS: &[u8] = b"use-findings";

/// The tree's entry for the last walk of the tests, of the analysis before the bodies of the state's `changed_since_walk`
/// changed.
const WALKED_TESTS: &[u8] = b"walked-tests";

/// The name of the tree of an analysis's tree that holds the files the cascade walk reaches from each file, over the
/// analysis named by the state's `reached_files`.
const REACHED_FILES: &[u8] = b"reached-files";

/// The name of the blob of an analysis's tree that holds each law file's last law check, which a build reads only when
/// it checks the laws outside a compile.
const CHECKED_LAWS: &[u8] = b"checked-laws";

/// The name of the blob of an analysis's tree that holds the class-likes and function-likes no file owns: the prelude's,
/// the standard library's and those of each vendor file the autoloader served.
const SHARED: &[u8] = b"shared";

/// Each name in the analysis tree that names no codebase part.
const TREE_NAMES: [&[u8]; 14] = [
    STATE,
    REST,
    MAPS,
    REFERENCES,
    HOSTED,
    HOSTED_STALE,
    EFFECT_SUMMARIES,
    EFFECTS,
    EFFECT_GROUPS,
    REACH,
    USE_FINDINGS,
    WALKED_TESTS,
    REACHED_FILES,
    CHECKED_LAWS,
];

/// The blob `tree` names `name`, with what it holds, or nothing when it is missing or doesn't decode.
fn read_part<T>(objects: &Objects, tree: &Tree, name: &[u8]) -> Option<(ObjectId, T)>
where
    T: serde::de::DeserializeOwned,
{
    let (_, id) = tree.get(name)?;

    Some((id, decode_part(objects.read_blob(id).ok()?).ok()?))
}

/// The name of the blob of an analysis's tree that holds the codebase part of the file `file_id`.
fn part_name(file_id: FileId) -> Vec<u8> {
    format!("{:016x}", file_id.as_u64()).into_bytes()
}

/// The file id [`part_name`] wrote into `name`, or none for the name of a part that holds no file.
fn part_file(name: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(name).ok().filter(|text| text.len() == 16)?;

    u64::from_str_radix(text, 16).ok()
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
    let owner = decode_part::<Option<(FileId, SavedCallTargets, Shared<StateHead>)>>(bytes).map_err(|error| {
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

/// The name of the blob of an analysis's tree that holds the files an analysis without the extension hosts changed
/// since the analysis with them left the [`HOSTED`] blob, which the next analysis with the hosts analyzes again.
const HOSTED_STALE: &[u8] = b"hosted-stale";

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
    /// The [`EFFECT_GROUPS`] blob.
    effect_groups: Option<ObjectId>,
    /// The [`REACH`] blob, by the name of the analysis whose law reach it holds.
    reach: Option<(ObjectId, ObjectId)>,
    /// The [`USE_FINDINGS`] blob, by the name of the analysis whose use findings it holds.
    use_findings: Option<(ObjectId, ObjectId)>,
    /// The [`REACHED_FILES`] tree, by the name of the analysis whose reached files it holds.
    reached_files: Option<(ObjectId, ObjectId)>,
    /// The [`EFFECT_SUMMARIES`] tree, and the blob of each file's effect summaries it names.
    summaries: (ObjectId, HashSet<ObjectId>),
    ahead: AnswersAhead,
}

/// Each of `file_states` by its file, in the order [`IncrementalAnalysisService::persist`] stores them.
fn owners_of(file_states: &HashMap<FileId, Shared<FileState>>) -> Vec<(&FileId, &Shared<FileState>)> {
    let mut owners: Vec<(&FileId, &Shared<FileState>)> = file_states.iter().collect();
    owners.sort_unstable_by_key(|(file_id, _)| **file_id);

    owners
}

/// A codebase as [`IncrementalAnalysisService::persist`] stores it: what no file owns, apart from the entries each copy
/// of a codebase shares and from the maps made from the rest, and the entries of each file.
#[derive(Debug)]
struct TakenApart {
    rest: CodebaseMetadata,
    shared: CodebaseMetadata,
    maps: DerivedMaps,
    entries: Vec<CodebaseEntries>,
}

impl TakenApart {
    /// Takes `codebase` apart, whose files hold `keys`, with each of its parts. The entries `prelude` holds are left out.
    fn of<'codebase>(
        codebase: &'codebase CodebaseMetadata,
        keys: &[&'codebase CodebaseEntryKeys],
        prelude: &CodebaseEntries,
    ) -> (CodebaseParts<'codebase>, Self) {
        let parts = codebase.parts(keys);
        let mut rest = parts.part(keys.len());
        let mut shared = rest.split_off_shared_entries();
        let maps = rest.split_off_derived_maps();
        shared.remove_entries_shared_with(prelude);
        let mut entries = codebase.file_entries(keys);
        entries.truncate(keys.len());

        (parts, Self { rest, shared, maps, entries })
    }
}

/// The answers that threads of their own read while the project loads, by their objects. An edit of a body leaves most
/// of them as they are, and the analysis then finds them read.
#[derive(Debug, Default)]
struct AnswersAhead(Mutex<HashMap<ObjectId, JoinHandle<Box<dyn Any + Send>>>>);

impl AnswersAhead {
    /// Starts to read the answer that `tree` names `name`.
    fn start<T>(&mut self, objects: &Objects, tree: &Tree, name: &[u8])
    where
        T: StoredAnswer + Send + 'static,
    {
        let Some((_, id)) = tree.get(name) else {
            return;
        };
        let objects = objects.clone();
        // Without the thread, the answer is read once it is asked for.
        if let Ok(reading) = std::thread::Builder::new().spawn(move || Box::new(T::read(&objects, id)) as Box<_>) {
            self.0.get_mut().unwrap_or_else(PoisonError::into_inner).insert(id, reading);
        }
    }

    /// The answer the object `id` holds, when it was read ahead, which it is only once.
    fn take<T: 'static>(&self, id: ObjectId) -> Option<T> {
        let reading = self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&id)?;

        *reading.join().ok()?.downcast::<Option<T>>().ok()?
    }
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
        T: StoredAnswer + 'static,
    {
        let (_, id) = stored.filter(|(stored, _)| *stored == name)?;

        self.read(id)
    }

    /// The answer the object `id` of the store holds, when it reads.
    fn read<T>(&self, id: ObjectId) -> Option<T>
    where
        T: StoredAnswer + 'static,
    {
        self.ahead.take(id).or_else(|| T::read(&self.objects, id))
    }
}

/// The last walk of the tests before an analysis.
struct WalkedBefore {
    walk: LastWalk,
    /// Each file whose bodies changed since it.
    changed: HashSet<FileId>,
}

enum LastWalk {
    Held(Box<Walked>),
    /// The [`WALKED_TESTS`] blob of the store the analysis was restored from.
    Stored(ObjectId),
}

impl StoredAnswer for Walked {
    fn read(objects: &Objects, id: ObjectId) -> Option<Self> {
        decoded(objects, id)
    }

    fn write(&self, batch: &Batch<'_>) -> Result<ObjectId, OrchestratorError> {
        batch.write_blob(&encode(self)?).map_err(not_stored)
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

/// The answers of the last effects solve, by each group of methods that call each other, for the next solve.
#[derive(Debug)]
enum HeldGroups {
    Solved(SolvedGroups),
    /// As a store writes them, a tenth of what they take decoded.
    Stored(Arc<[u8]>),
}

impl HeldGroups {
    /// The bytes a store writes, which are all it holds from then on.
    fn bytes(&mut self) -> Result<&[u8], OrchestratorError> {
        if let Self::Solved(groups) = self {
            *self = Self::Stored(Arc::from(encode(groups)?));
        }

        match self {
            Self::Stored(bytes) => Ok(bytes),
            Self::Solved(_) => unreachable!("the groups were encoded above"),
        }
    }
}

/// The blobs of an effects solve: the effects', after the name of the analysis they are of, and the groups' answers'.
type StoredSolve = (Option<(ObjectId, ObjectId)>, Option<ObjectId>);

/// An analysis [`IncrementalAnalysisService::persist`] stored, decoded, for [`IncrementalAnalysisService::take`] to take
/// as the state of its last analysis.
pub struct StoredAnalysis {
    objects: Objects,
    tree: Tree,
    key: Vec<u8>,
    state: Persisted<'static>,
    references: (ObjectId, ReferenceGraphs<'static>),
    codebase: CodebaseMetadata,
    prelude_entries: Arc<CodebaseEntries>,
    rest: StoredRest,
    parts: HashMap<Vec<u8>, StoredPart>,
    file_states: HashMap<FileId, Shared<FileState>>,
    hosted_files: HashMap<FileId, Shared<HostedFile>>,
    hosted_parts: HashMap<FileId, CodebaseMetadata>,
    ahead: AnswersAhead,
}

impl StoredAnalysis {
    /// Reads the tree `root` of `objects`, which [`IncrementalAnalysisService::persist`] stored under `key`, and joins its
    /// codebase again from its parts. It reads nothing of the project, so it runs while the project loads. Gives `None`
    /// when the tree or one of its blobs is missing or holds no state, and when its state wasn't stored under `key`.
    #[must_use]
    pub fn read(objects: &Objects, root: ObjectId, key: &[u8]) -> Option<Self> {
        let tree = objects.read_tree(root).ok()?;
        let bytes = tree
            .get(STATE)
            .and_then(|(_, id)| objects.read_blob(id).ok())
            .filter(|bytes| bytes.strip_prefix(key).is_some())?;
        let named: Vec<(Vec<u8>, ObjectId)> = tree
            .iter()
            .filter(|(name, ..)| !TREE_NAMES.contains(name))
            .map(|(name, _, id)| (name.to_vec(), id))
            .collect();
        let mut ahead = AnswersAhead::default();
        ahead.start::<Effects>(objects, &tree, EFFECTS);
        ahead.start::<(UseFindings, UseFindings)>(objects, &tree, USE_FINDINGS);
        ahead.start::<Walked>(objects, &tree, WALKED_TESTS);
        #[cfg(not(target_arch = "wasm32"))]
        ahead.start::<Reach>(objects, &tree, REACH);
        // The maps an edit reads are decoded meanwhile too.
        let maps = || {
            let (_, id) = tree.get(MAPS)?;
            let named = objects.read_tree(id).ok()?;
            let maps = DerivedMaps::read(|name| objects.read_blob(named.get(name.as_bytes())?.1).ok())?;
            let ids = DerivedMaps::NAMES.iter().map(|name| Some(named.get(name.as_bytes())?.1));
            let ids = ids.collect::<Option<Vec<ObjectId>>>()?;
            maps.decode();

            Some((maps, ids))
        };
        // What takes long to decode is decoded at once.
        let (((state, rest), (references, maps)), (prelude, parts)) = rayon::join(
            || {
                rayon::join(
                    || {
                        (
                            bytes.strip_prefix(key).map(|state| decode_part::<Persisted<'static>>(state.to_vec())),
                            read_part::<CodebaseMetadata>(objects, &tree, REST),
                        )
                    },
                    || {
                        let references = || read_part::<ReferenceGraphs<'static>>(objects, &tree, REFERENCES);

                        rayon::join(references, maps)
                    },
                )
            },
            || {
                rayon::join(
                    || {
                        let prelude = mago_prelude::Prelude::entries().ok()?;
                        let entries = Arc::new(prelude.shared_entries());

                        Some((prelude.into_joined(), entries))
                    },
                    || {
                        named
                            .into_par_iter()
                            .map(|(name, id)| {
                                let bytes = objects.read_blob(id).ok()?;
                                let (mut file, part, hosted_part) = decode_part::<PartBlob>(bytes).ok()?;
                                if let Some((_, call_targets, state, _)) = &mut file {
                                    state.call_targets = std::mem::take(call_targets);
                                }
                                let entries = part.shared_entries();

                                Some((name, id, (file, part.into_joined(), hosted_part), entries))
                            })
                            .collect::<Option<Vec<_>>>()
                    },
                )
            },
        );
        let (Some(Ok(state)), Some((rest_id, rest)), Some(references)) = (state, rest, references) else {
            return None;
        };
        let ((maps, map_ids), (prelude, prelude_entries), parts) = (maps?, prelude?, parts?);
        let mut file_states = HashMap::default();
        let mut stored = HashMap::default();
        let mut joined = Vec::with_capacity(parts.len());
        let mut hosted_files = HashMap::default();
        let mut hosted_parts = HashMap::default();
        for (name, id, (file, part, hosted_part), entries) in parts {
            let hosted_entries = hosted_part.as_deref().map(CodebaseMetadata::shared_entries);
            let (state, hosted) = match file {
                Some((file_id, _, state, hosted)) => {
                    file_states.insert(file_id, Shared::clone(&state));
                    if let Some(hosted) = &hosted {
                        hosted_files.insert(file_id, Shared::clone(hosted));
                    }
                    if let Some(hosted_part) = hosted_part {
                        hosted_parts.insert(file_id, *hosted_part);
                    }
                    (Some(state), hosted)
                }
                None => (None, None),
            };
            stored.insert(name, StoredPart { id, state, entries, hosted, hosted_entries });
            joined.push(part);
        }
        let mut codebase = rest.clone();
        codebase.put_derived_maps(maps.clone());
        let stored_rest = StoredRest { id: rest_id, rest, maps, map_ids };
        codebase.join(std::iter::once(prelude).chain(joined));

        Some(Self {
            objects: objects.clone(),
            tree,
            key: key.to_vec(),
            state,
            references,
            codebase,
            prelude_entries,
            rest: stored_rest,
            parts: stored,
            file_states,
            hosted_files,
            hosted_parts,
            ahead,
        })
    }
}

/// What no file owns of a stored codebase: the [`REST`] blob with what it holds, and each of the [`DerivedMaps`] with
/// its blob.
#[derive(Debug)]
struct StoredRest {
    id: ObjectId,
    rest: CodebaseMetadata,
    maps: DerivedMaps,
    map_ids: Vec<ObjectId>,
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
fn kept_when_equal(previous: Shared<SymbolReferences>, mut references: SymbolReferences) -> Shared<SymbolReferences> {
    if *previous == references {
        return previous;
    }
    references.settle();

    Shared::new(references)
}

/// What a codebase part's blob holds: the ID of the file that owns the part, the call targets and the state of the file,
/// with what the analysis with the extension hosts gave the file apart from that state, or none for the [`SHARED`]
/// part, then the part itself, and the part as the analysis with the hosts holds it, where it holds anything else. The
/// file's state starts with its `content_hash`, which a [`StateHead`] reads from the state's stored bytes, so
/// [`saved_call_targets`] decodes the call targets and that hash alone.
type PartBlob = (
    Option<(FileId, CallTargets, Shared<FileState>, Option<Shared<HostedFile>>)>,
    Box<CodebaseMetadata>,
    Option<Box<CodebaseMetadata>>,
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
    declarations: Option<Option<FileDeclarations>>,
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
            declarations: differing(&plain.declarations, &hosted.declarations),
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
        set(&mut state.declarations, self.declarations.as_ref());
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
    before_issues: Option<Cow<'state, IssueCollection>>,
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
    codebase: Arc<CodebaseMetadata>,
    prelude_entries: Arc<CodebaseEntries>,
    native_symbol_references: Shared<SymbolReferences>,
    external_symbol_references: Shared<SymbolReferences>,
    late_symbol_references: Shared<SymbolReferences>,
    pass_reads: ExtensionReads,
    codebase_issues: IssueCollection,
    lifecycle_issues: IssueCollection,
    before_issues: IssueCollection,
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
    /// The names each binding the pass changed answers.
    bindings: WordSet,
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
    /// What the project-level hooks and every callback of the hosts' pass read, for every file.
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
    /// The before-analysis hooks' errors, which they report on the whole codebase each time they run, or none when the
    /// analysis had no extension host to run them.
    before_issues: Option<IssueCollection>,
    per_file_effect_summaries: HashMap<FileId, Vec<EffectSummary>>,
    /// The errors of each package's PHP# file the analysis summarized.
    per_file_package_errors: HashMap<FileId, IssueCollection>,
    /// What the analysis gave the lowering of each PHP# file it analyzed, with whether the file's code reaches a PHP#
    /// extension member, when it kept lowering inputs.
    lowering_inputs: HashMap<FileId, (LoweringInput, bool)>,
}

/// A part of the tree [`IncrementalAnalysisService::persist`] stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The codebase part, and the state, of one file.
    File(FileId),
    /// The class-likes and function-likes no file owns.
    Shared,
    /// The analysis's state, without the codebase parts.
    State,
    /// The reference graphs.
    References,
    /// The state of the extension hosts' analysis.
    Hosted,
}

/// What an [`IncrementalAnalysisService`] did, which [`IncrementalAnalysisService::work`] reads.
///
/// It is what an edit's analysis, compile and store recomputed, as a database's recomputation events are, so a test of
/// an edit checks that it recomputed only what the edit changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    /// The methods the last recheck asked alone of a file it did not analyze whole, each by its class and its key.
    pub asked_methods: Vec<(Word, Word)>,
    /// The files a compile analyzed again to lower them.
    pub analyzed_to_lower: HashSet<FileId>,
    /// The files a compile lowered, once for each time it lowered one.
    pub lowered: Vec<FileId>,
    /// The file a compile built the input paths of, in the order it built them.
    pub inputs_built: Vec<FileId>,
    /// The parts the last [`IncrementalAnalysisService::persist`] encoded again.
    pub encoded_parts: HashSet<Part>,
    /// How many times the service solved the project's effects.
    pub solves: usize,
    /// How many groups of methods the service solved the effects of, rather than took a kept answer for.
    pub groups_solved: usize,
    /// How many files' effect summaries the service read from a store.
    pub summaries_read: usize,
    /// How many times a compile walked the reach of the project's laws.
    pub reach_walks: usize,
    /// How many times a project-wide pass looked for the too-wide members and the unused classes.
    pub use_checks: usize,
    /// How many times a compile walked the cascade edges of the project.
    pub cascade_walks: usize,
    /// How many times the service named the codebase's declarations.
    pub declarations_names: usize,
    /// The name of each file whose compiled key a compile computed again, in the order it computed them.
    pub current_keys: Vec<FileId>,
    /// How many files a compile kept without lowering them again, whose compiled bytes the record keeps as it read them.
    pub kept_files: usize,
    /// The files the last pass analyzed again.
    pub analyzed_files: HashSet<FileId>,
    /// The law files [`IncrementalAnalysisService::law_refusals`] checked, since no check of theirs held.
    pub checked_law_files: HashSet<FileId>,
}

/// Whether `file` is plain PHP of the project outside its sources, read for its uses alone: an included file under the
/// workspace that the vendor folder doesn't hold.
fn is_plain_caller(file: &File) -> bool {
    file.file_type == FileType::Vendored
        && !Dialect::of(file).is_sharp()
        && !file.name.starts_with(b"/")
        && !file.name.starts_with(b"vendor/")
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
    /// Shared with a thread that reads it while the service goes on.
    codebase: Arc<CodebaseMetadata>,
    /// The reference graphs, each a copy a store that holds it shares until a pass gives a graph that differs.
    native_symbol_references: Shared<SymbolReferences>,
    external_symbol_references: Shared<SymbolReferences>,
    late_symbol_references: Shared<SymbolReferences>,
    prelude: fn() -> (CodebaseMetadata, SymbolReferences),
    settings: Settings,
    parser_settings: ParserSettings,
    file_states: HashMap<FileId, Shared<FileState>>,
    /// What the project-level hooks and every callback of the hosts' pass read in the last analysis, which counts for
    /// every file, since a host can answer a later file from what it read for an earlier one.
    pass_reads: ExtensionReads,
    plugin_registry: Arc<PluginRegistry>,
    initialized: bool,
    codebase_issues: IssueCollection,
    lifecycle_issues: IssueCollection,
    /// The before-analysis hooks' errors, as the last analysis that ran them gave them. A build whose hosts' run
    /// still stands starts no host, and reports these again.
    before_issues: IssueCollection,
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
    prelude_entries: Arc<CodebaseEntries>,
    /// Each codebase part of the analysis tree the service last stored or restored, by its name in the tree, so
    /// [`Self::persist`] writes again only the parts that changed since.
    stored: Mutex<HashMap<Vec<u8>, StoredPart>>,
    /// The reference graphs' blob of the analysis tree the service last stored or restored, so [`Self::persist`] writes
    /// it again only when a graph changed since.
    stored_references: Mutex<Option<StoredReferences>>,
    /// What no file owns of the codebase, as the last tree the service stored or restored holds it.
    stored_rest: Mutex<Option<StoredRest>>,
    /// The analysis with the extension hosts that [`Self::restore`] read beside the one without them, until
    /// [`Self::analyze_with_hosts`] lays it over that one.
    hosted: Option<HostedLayer>,
    /// The analysis without the extension hosts as it was when [`Self::analyze_with_hosts`] laid the hosts' analysis
    /// over it, which [`Self::persist`] stores beside the hosts' one.
    plain: Option<Box<PlainLayer>>,
    /// What the last pass changed, which [`Self::analyze_with_hosts`] rechecks with the hosts.
    last_change: Option<PassChange>,
    /// What the tests of the last analysis reach, once a caller walked them.
    walked: Arc<OnceLock<Walked>>,
    /// Whether [`Self::walk_tests_ahead`] walks the tests of the last analysis.
    walks_ahead: AtomicBool,
    /// The last walk of the tests before that, while only bodies changed since.
    walked_before: Mutex<Option<WalkedBefore>>,
    /// Whether [`Self::analyze_with_hosts`] analyzed with the hosts with no analysis without them under it, which
    /// [`Self::persist`] then never stores, since the analysis a compile lowers from never holds what the hosts gave.
    hosted_alone: Option<Vec<u8>>,
    /// The [`HOSTED`] blob of the tree [`Self::restore`] took without the extension hosts' key, which it can't decode,
    /// after the state's key, with the files analyses without the hosts changed since, so [`Self::persist`] stores it
    /// again under its own key beside each part that kept the hosts' copy of its file, and those files.
    kept_hosted: Mutex<Option<(Vec<u8>, HashSet<FileId>)>>,
    /// The files [`Self::restore`] read as changed since the analysis with the hosts it took, which
    /// [`Self::analyze_with_hosts`] analyzes again.
    stale_hosted: HashSet<FileId>,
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
    /// The only files [`Self::compile`] lowers, or every PHP# file of the workspace with `None`.
    lowering_files: Option<HashSet<FileId>>,
    /// What [`Self::compile_ahead`] lowered, which the next [`Self::compile`] takes.
    lowered_ahead: Option<compile::Ahead>,
    /// Whether a [`Self::persist`] follows the next compile, and the codebase that compile took apart for it.
    persists_next: bool,
    taken_apart: Arc<OnceLock<Mutex<Option<TakenApart>>>>,
    /// The `.sharp` files under `includes` a compile checks as files of the project, which no extension host analyzes or
    /// reports on, as none does on a `.php` include.
    included_files: HashSet<FileId>,
    /// Whether a compile names no file outside the project's folder as an input, as [`Self::with_package_sources_only`]
    /// says.
    package_sources_only: bool,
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
    /// Each group's answer the last solve made, encoded as [`SolvedGroups`] is, which the next takes: each is kept by
    /// all that decides it, so no change makes one wrong.
    solved_groups: Mutex<Option<HeldGroups>>,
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
    /// Each law file's last law check, with its refusals and the files its laws reached, which hold until the file or
    /// one of those is analyzed again.
    #[cfg(not(target_arch = "wasm32"))]
    checked_laws: compile::LawChecks,
    /// The findings of the too-wide members and of the unused classes the last project-wide pass made or read, which
    /// [`Self::persist`] stores.
    use_findings: Option<Held<(UseFindings, UseFindings)>>,
    /// The ID of the blob of the standard library's effect summaries, which [`Self::effects_name`] names.
    library_summaries: OnceLock<ObjectId>,
    /// What the service did, which [`Self::work`] gives, held once a caller asks with [`Self::recording_work`].
    work: Option<Mutex<Work>>,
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
            .field("before_issues", &self.before_issues.len())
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
            .field(
                "stored_rest",
                &self.stored_rest.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|stored| stored.id),
            )
            .field("hosted", &self.hosted.as_ref().map(|hosted| hosted.files.len()))
            .field("plain", &self.plain.as_ref().map(|plain| plain.file_states.len()))
            .field("last_change", &self.last_change.as_ref().map(|change| change.deleted.len()))
            .field("hosted_alone", &self.hosted_alone.is_some())
            .field("kept_hosted", &self.kept_hosted.lock().unwrap_or_else(PoisonError::into_inner).is_some())
            .field("stale_hosted", &self.stale_hosted.len())
            .field("analyzed_files", &self.analyzed_files.len())
            .field("namespace_classes", &self.namespace_classes)
            .field("changing_members", &self.changing_members)
            .field("extern_namespaces", &self.extern_namespaces)
            .field("use_progress_bars", &self.use_progress_bars)
            .field("keeps_lowering_inputs", &self.keeps_lowering_inputs)
            .field("keeps_scans", &self.keeps_scans)
            .field("scans", &self.scans)
            .field("node_analysis_files", &self.node_analysis_files.as_ref().map(HashSet::len))
            .field("lowering_files", &self.lowering_files.as_ref().map(HashSet::len))
            .field("lowered_ahead", &self.lowered_ahead.is_some())
            .field("included_files", &self.included_files.len())
            .field("package_sources_only", &self.package_sources_only)
            .field("autoloader", &self.autoloader.is_some())
            .field("autoloaded", &self.autoloaded.len())
            .field("declared_returns", &self.declared_returns.len())
            .field("class_logs", &self.class_logs)
            .field("library", &self.library.is_some())
            .field("effects", &self.effects.get().map(|(name, _)| name))
            .field("solved_groups", &self.solved_groups.lock().unwrap_or_else(PoisonError::into_inner).is_some())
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
            .field("recording", &self.work.is_some());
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

    /// Records what the service does, which [`Self::work`] gives, as salsa calls an event callback only when the
    /// database sets one: a service no caller asked to record takes no lock and builds no record while it works.
    #[must_use]
    pub fn recording_work(mut self) -> Self {
        self.work = Some(Mutex::default());

        self
    }

    /// What the service did since [`Self::recording_work`], or nothing when no caller asked.
    #[must_use]
    pub fn work(&self) -> Work {
        self.work.as_ref().map_or_else(Work::default, |work| Work {
            analyzed_files: self.analyzed_files.clone(),
            ..work.lock().unwrap_or_else(PoisonError::into_inner).clone()
        })
    }

    /// Runs `record` on the record of what the service did, when a caller asked for one.
    fn count(&self, record: impl FnOnce(&mut Work)) {
        if let Some(work) = &self.work {
            record(&mut work.lock().unwrap_or_else(PoisonError::into_inner));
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
            codebase: Arc::default(),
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
            before_issues: IssueCollection::default(),
            analysis_snapshots: HashMap::default(),
            codebase_scan_plan: None,
            codebase_scan_files: HashMap::default(),
            refinements: StableMap::default(),
            codebase_scan_unsent: false,
            prelude_entries: Arc::new(CodebaseMetadata::default().shared_entries()),
            stored: Mutex::default(),
            stored_references: Mutex::default(),
            stored_rest: Mutex::default(),
            hosted: None,
            plain: None,
            last_change: None,
            walked: Arc::default(),
            walks_ahead: AtomicBool::new(false),
            walked_before: Mutex::default(),
            hosted_alone: None,
            kept_hosted: Mutex::default(),
            stale_hosted: HashSet::default(),
            analyzed_files: HashSet::default(),
            namespace_classes: NamespaceClasses::default(),
            changing_members: ChangingMembers::default(),
            extern_namespaces: ExternNamespaces::default(),
            use_progress_bars: false,
            keeps_lowering_inputs: false,
            keeps_scans: false,
            scans: Scans::default(),
            node_analysis_files: None,
            lowering_files: None,
            lowered_ahead: None,
            persists_next: false,
            taken_apart: Arc::default(),
            included_files: HashSet::default(),
            package_sources_only: false,
            autoloader: None,
            autoloaded: Vec::new(),
            declared_returns: StableMap::default(),
            class_logs: ClassLogs::default(),
            library: None,
            effects: OnceLock::new(),
            solved_groups: Mutex::new(None),
            queries: Mutex::default(),
            #[cfg(not(target_arch = "wasm32"))]
            reach: None,
            #[cfg(not(target_arch = "wasm32"))]
            reached_files: None,
            #[cfg(not(target_arch = "wasm32"))]
            checked_laws: compile::LawChecks::default(),
            use_findings: None,
            library_summaries: OnceLock::new(),
            work: None,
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

    /// Keeps the extension hosts from analyzing or reporting on `included_files`: the `.sharp` files under `includes` a
    /// compile checks as files of the project, which only the checker's own errors refuse.
    #[must_use]
    pub fn with_included_files(mut self, included_files: impl IntoIterator<Item = FileId>) -> Self {
        self.included_files = included_files.into_iter().collect();
        self
    }

    /// Names no file outside the project's folder as an input of a compiled file, as the compile of a package that is
    /// loaded on another machine does: that machine holds the package alone, and `composer.lock` stands for the rest.
    #[must_use]
    pub fn with_package_sources_only(mut self) -> Self {
        self.package_sources_only = true;
        self
    }

    /// Takes the standard library from `library`, its codex, in place of its files, which the database then holds only
    /// as built-in files that no analysis scans. With none, a project's analysis has no library but the files it holds.
    #[must_use]
    pub fn with_library(mut self, library: Option<Arc<LibraryCodex>>) -> Self {
        self.library = library;
        self.effects.take();
        self.library_summaries.take();
        self
    }

    /// Draws a progress bar for each file pass when `use_progress_bars` is set.
    #[must_use]
    pub fn with_progress_bars(mut self, use_progress_bars: bool) -> Self {
        self.use_progress_bars = use_progress_bars;
        self
    }

    /// Discards every result of past analyses, so the next analysis must be [`analyze()`](Self::analyze).
    ///
    /// Call this after an analysis fails: a failed analysis leaves its state half updated.
    pub fn reset(&mut self) {
        self.take_codebase(CodebaseMetadata::new());
        self.native_symbol_references = Shared::default();
        self.external_symbol_references = Shared::default();
        self.late_symbol_references = Shared::default();
        self.file_states.clear();
        self.initialized = false;
        self.codebase_issues = IssueCollection::default();
        self.lifecycle_issues = IssueCollection::default();
        self.before_issues = IssueCollection::default();
        self.analysis_snapshots.clear();
        self.codebase_scan_plan = None;
        self.codebase_scan_unsent = false;
        self.stored.get_mut().unwrap_or_else(PoisonError::into_inner).clear();
        self.hosted = None;
        self.plain = None;
        self.last_change = None;
        self.forget_walk();
        self.hosted_alone = None;
        *self.kept_hosted.get_mut().unwrap_or_else(PoisonError::into_inner) = None;
        self.stale_hosted.clear();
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

    /// Writes what the last effects solve left into `batch`, unless the store of `objects` holds it: the effects, by the
    /// name of the analysis they are of, and the answer of each group.
    fn store_solve(&self, batch: &Batch<'_>, objects: &Objects) -> Result<StoredSolve, OrchestratorError> {
        let (stored_effects, stored_groups) = self
            .queries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|store| store.objects.folder() == objects.folder())
            .map_or((None, None), |store| (store.effects, store.effect_groups));
        let (effects, groups) = rayon::join(
            || {
                let Some((name, effects)) = self.effects.get() else {
                    return Ok(
                        stored_effects.filter(|(stored, _)| *stored == self.effects_name(self.declarations_name()))
                    );
                };
                let blob = match stored_effects {
                    Some((stored, blob)) if stored == *name => blob,
                    _ => effects.write(batch)?,
                };

                Ok::<_, OrchestratorError>(Some((*name, blob)))
            },
            || match &mut *self.solved_groups.lock().unwrap_or_else(PoisonError::into_inner) {
                Some(groups) => batch.write_blob(groups.bytes()?).map(Some).map_err(not_stored),
                None => Ok(stored_groups),
            },
        );

        Ok((effects?, groups?))
    }

    /// Has the next compile take the codebase apart while it lowers the changed files, for the [`Self::persist`] after it.
    pub fn persist_after_compile(&mut self) {
        self.persists_next = true;
    }

    /// Starts to take the codebase apart for [`Self::persist`] on a thread of its own, when
    /// [`Self::persist_after_compile`] asked for it. A store of the analysis with the extension hosts takes the one
    /// without them apart itself.
    fn take_apart_ahead(&self) {
        if !self.persists_next || self.plain.is_some() {
            return;
        }
        let taken = Arc::clone(&self.taken_apart);
        let codebase = self.shared_codebase();
        let prelude = self.prelude_entries.clone();
        let states: Vec<Shared<FileState>> =
            owners_of(&self.file_states).into_iter().map(|(_, state)| Shared::clone(state)).collect();
        // Without the thread, the store takes it apart.
        let _ = std::thread::Builder::new().name("parts".to_owned()).spawn(move || {
            let keys: Vec<&CodebaseEntryKeys> = states.iter().map(|state| &state.entry_keys).collect();
            taken.get_or_init(|| Mutex::new(Some(TakenApart::of(&codebase, &keys, &prelude).1)));
        });
    }

    /// What the thread of [`Self::take_apart_ahead`] makes, once it is made, or none when none was asked for or it is
    /// taken already. That thread does all of it itself, so a thread of the pool may wait for it.
    fn taken_ahead(&self) -> Option<TakenApart> {
        // Of a thread that hasn't come to it yet, nothing is awaited.
        self.taken_apart.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Takes `codebase` as the analysis's, which was never taken apart.
    fn take_codebase(&mut self, codebase: CodebaseMetadata) {
        self.codebase = Arc::new(codebase);
        self.taken_apart = Arc::default();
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
    /// it. An analysis with the extension hosts over none without them is stored with their key, so only a restore
    /// with those hosts takes it.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when no analysis ran, when a vendor file the autoloader served has no path or no
    /// status to read it again by, when the state does not encode, or when an object can't be written.
    pub fn persist(&self, key: &[u8], marker: i64, objects: &Objects) -> Result<ObjectId, OrchestratorError> {
        if !self.initialized {
            return Err(OrchestratorError::General("no analysis ran".to_string()));
        }
        let plain = self.plain.as_deref();
        let autoloaded = plain.map_or(&self.autoloaded, |plain| &plain.autoloaded);
        let Some(autoloaded) = self.served_files(autoloaded, marker) else {
            return Err(OrchestratorError::General(
                "a vendor file the analysis read has no path or status to read it again by".to_string(),
            ));
        };
        let owners = owners_of(plain.map_or(&self.file_states, |plain| &plain.file_states));
        let codebase = plain.map_or(&self.codebase, |plain| &plain.codebase);
        let keys: Vec<&CodebaseEntryKeys> = owners.iter().map(|(_, state)| &state.entry_keys).collect();
        let batch = objects.batch().map_err(not_stored)?;
        // What the effects solve left is encoded while the codebase is taken apart.
        let prelude = plain.map_or(&self.prelude_entries, |plain| &plain.prelude_entries);
        let ((parts, taken), solve) = rayon::join(
            || match self.taken_ahead().filter(|_| plain.is_none()) {
                Some(taken) => (codebase.parts(&keys), taken),
                None => TakenApart::of(codebase, &keys, prelude),
            },
            || self.store_solve(&batch, objects),
        );
        let TakenApart { rest, shared, maps, entries } = taken;
        let (effects, effect_groups) = solve?;
        let left = vec![shared.shared_entries()];
        let (hosted_files, hosted_parts, hosted_entries, only): (_, _, Vec<Option<CodebaseEntries>>, _) = match plain {
            Some(plain) => {
                let (files, parts, entries, only) = self.hosted_parts(plain, &owners);

                (files, Some(parts), entries.into_iter().take(owners.len()).map(Some).collect(), only)
            }
            None => (owners.iter().map(|_| None).collect(), None, owners.iter().map(|_| None).collect(), Vec::new()),
        };
        let mut last = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        let mut kept: Vec<(Vec<u8>, StoredPart)> = Vec::new();
        let mut kept_hosted = self.kept_hosted.lock().unwrap_or_else(PoisonError::into_inner);
        let mut behind: Vec<FileId> = Vec::new();
        if let (None, Some((_, before))) = (plain, kept_hosted.as_ref()) {
            for ((file_id, state), entries) in owners.iter().zip(&entries) {
                let name = part_name(**file_id);
                let unchanged = last
                    .get(&name)
                    .is_some_and(|part| part.state.as_ref().is_some_and(|stored| Shared::ptr_eq(stored, state)));
                if !unchanged || before.contains(*file_id) {
                    behind.push(**file_id);
                }
                let holds = unchanged
                    && last.get(&name).is_some_and(|part| {
                        (part.hosted.is_some() || part.hosted_entries.is_some())
                            && part.entries.shares_entries_with(entries)
                    });
                if let Some(part) = last.remove(&name).filter(|_| holds) {
                    kept.push((name, part));
                }
            }
        }
        let summaries: Vec<EffectSummaries> = owners
            .iter()
            .map(|(_, state)| state.effect_summaries.clone())
            .chain(hosted_files.iter().flatten().filter_map(|file| file.effect_summaries.clone()))
            .chain(kept.iter().filter_map(|(_, part)| part.hosted.as_ref()?.effect_summaries.clone()))
            .chain(only.iter().map(|(_, state, _)| state.effect_summaries.clone()))
            .collect();
        // Each part by its name and its head, with the entries it holds and the hosts' copy of them, its file's place
        // among the owners, and the part itself for the [`SHARED`] part, which the rest gave already.
        let mut named: Vec<Named> = owners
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
        if !kept.is_empty() {
            let kept_names: HashSet<&[u8]> = kept.iter().map(|(name, _)| name.as_slice()).collect();
            named.retain(|(name, ..)| !kept_names.contains(name.as_slice()));
        }
        let previous = &*last;
        let unstored = named.len().saturating_sub(previous.len());
        let mut stored: Vec<(Vec<u8>, StoredPart, bool)> = threads::spread(unstored, || {
            named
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
                .collect::<Result<_, OrchestratorError>>()
        })?;
        stored.extend(kept.into_iter().map(|(name, part)| (name, part, false)));
        let mut queries = self.queries.lock().unwrap_or_else(PoisonError::into_inner);
        let same_store = queries.as_ref().filter(|store| store.objects.folder() == objects.folder());
        let (summaries_tree, summaries_held) = store_summaries(
            summaries,
            &batch,
            same_store.map(|store| &store.summaries),
            queries.as_ref().map(|store| &store.objects),
        )?;
        let declarations = self.declarations_name();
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
        #[cfg(not(target_arch = "wasm32"))]
        let checked_laws = self.checked_laws.store(&batch, objects)?;
        #[cfg(target_arch = "wasm32")]
        let (reach, reached_files): (Option<(ObjectId, ObjectId)>, Option<(ObjectId, ObjectId)>) = (None, None);
        #[cfg(target_arch = "wasm32")]
        let checked_laws: Option<(Option<ObjectId>, ObjectId)> = None;
        let use_findings = self.stored_answer(
            declarations,
            self.use_findings.as_ref(),
            &file_ids(&self.test_files()),
            references,
            references_id,
            stored_answer(|store| store.use_findings),
            &batch,
        )?;

        // A walk of the analysis with the extension hosts is none of the analysis the store restores first.
        let of_this = self.plain.is_none() && self.hosted_alone.is_none();
        let (walked_tests, changed_since_walk) = match self.finished_walk() {
            _ if !of_this => (None, Vec::new()),
            Some(walked) => (Some(walked.write(&batch)?), Vec::new()),
            None => match &*self.walked_before.lock().unwrap_or_else(PoisonError::into_inner) {
                Some(WalkedBefore { walk, changed }) => {
                    let walk = match walk {
                        LastWalk::Held(walked) => Some(walked.write(&batch)?),
                        LastWalk::Stored(id) => same_store.map(|_| *id),
                    };
                    let mut changed: Vec<FileId> = changed.iter().copied().collect();
                    changed.sort_unstable();

                    (walk, changed)
                }
                None => (None, Vec::new()),
            },
        };

        let pass_reads = plain.map_or(&self.pass_reads, |plain| &plain.pass_reads);
        let codebase_issues = plain.map_or(&self.codebase_issues, |plain| &plain.codebase_issues);
        let lifecycle_issues = plain.map_or(&self.lifecycle_issues, |plain| &plain.lifecycle_issues);
        let before_issues = plain.map_or(&self.before_issues, |plain| &plain.before_issues);
        let namespace_classes = plain.map_or(&self.namespace_classes, |plain| &plain.namespace_classes);
        let changing_members = plain.map_or(&self.changing_members, |plain| &plain.changing_members);
        let extern_namespaces = plain.map_or(&self.extern_namespaces, |plain| &plain.extern_namespaces);
        let declared_returns = plain.map_or(&self.declared_returns, |plain| &plain.declared_returns);
        let class_logs = plain.map_or(&self.class_logs, |plain| &plain.class_logs);
        let codebase_scan_files = plain.map_or(&self.codebase_scan_files, |plain| &plain.codebase_scan_files);
        let refinements = plain.map_or(&self.refinements, |plain| &plain.refinements);
        let state = Persisted {
            pass_reads: Cow::Borrowed(pass_reads),
            codebase_issues: Cow::Borrowed(codebase_issues),
            lifecycle_issues: Cow::Borrowed(lifecycle_issues),
            before_issues: Cow::Borrowed(before_issues),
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
            changed_since_walk,
            reached_files: reached_files.map(|(name, _)| *name.as_bytes()),
            checked_laws: checked_laws.and_then(|(reach, _)| reach).map(|name| *name.as_bytes()),
            hosted_alone: self.hosted_alone.as_deref().map(Cow::Borrowed),
        };
        let mut bytes = key.to_vec();
        bytes.extend(encode_part(&state)?);
        // An edit of a body leaves what no file owns as it was, so the blob that holds it stands.
        let mut stored_rest = self.stored_rest.lock().unwrap_or_else(PoisonError::into_inner);
        let last_rest = stored_rest.take().filter(|_| same_store.is_some());
        let rest_id = match &last_rest {
            Some(last) if last.rest == rest => last.id,
            _ => batch.write_blob(&encode_part(&rest)?).map_err(not_stored)?,
        };
        let changed = maps
            .encode_changed(last_rest.as_ref().map(|last| &last.maps))
            .map_err(|error| OrchestratorError::General(format!("The analysis does not encode: {error}.")))?;
        let map_ids = changed
            .into_iter()
            .enumerate()
            .map(|(place, bytes)| match (bytes, &last_rest) {
                (Some(bytes), _) => batch.write_blob(&bytes).map_err(not_stored),
                (None, Some(last)) => Ok(last.map_ids[place]),
                (None, None) => unreachable!("with no last maps, each map is encoded"),
            })
            .collect::<Result<Vec<ObjectId>, OrchestratorError>>()?;
        let mut maps_tree = Tree::new();
        for (name, id) in DerivedMaps::NAMES.iter().zip(&map_ids) {
            maps_tree.insert(name.as_bytes(), Kind::Blob, *id);
        }
        let maps_id = batch.write_tree(&maps_tree).map_err(not_stored)?;
        *stored_rest = Some(StoredRest { id: rest_id, rest, maps, map_ids });
        let mut tree = Tree::new();
        let mut hosted_bytes = 0;
        if let Some(plain) = plain {
            let Some(hosted_autoloaded) = self.served_files(&self.autoloaded, marker) else {
                return Err(OrchestratorError::General(
                    "a vendor file the extension hosts read has no path or status to read it again by".to_string(),
                ));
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
                before_issues: apart(&self.before_issues, before_issues),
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
        } else if let Some((rest, before)) = kept_hosted.as_mut() {
            let mut hosted = key.to_vec();
            hosted.extend(&*rest);
            tree.insert(HOSTED, Kind::Blob, batch.write_blob(&hosted).map_err(not_stored)?);
            if !behind.is_empty() {
                tree.insert(HOSTED_STALE, Kind::Blob, batch.write_blob(&encode_part(&behind)?).map_err(not_stored)?);
            }
            *before = behind.iter().copied().collect();
        }
        tracing::debug!(
            "Stored the analysis, encoding {} of its {} codebase parts again, its state of {} bytes and the extension \
             hosts' state of {hosted_bytes} bytes.",
            stored.iter().filter(|(.., encoded)| *encoded).count(),
            stored.len(),
            bytes.len()
        );
        tree.insert(STATE, Kind::Blob, batch.write_blob(&bytes).map_err(not_stored)?);
        tree.insert(REST, Kind::Blob, rest_id);
        tree.insert(MAPS, Kind::Tree, maps_id);
        tree.insert(REFERENCES, Kind::Blob, references_id);
        tree.insert(EFFECT_SUMMARIES, Kind::Tree, summaries_tree);
        if let Some((_, blob)) = effects {
            tree.insert(EFFECTS, Kind::Blob, blob);
        }
        if let Some(blob) = effect_groups {
            tree.insert(EFFECT_GROUPS, Kind::Blob, blob);
        }
        if let Some((_, blob)) = reach {
            tree.insert(REACH, Kind::Blob, blob);
        }
        if let Some((_, blob)) = use_findings {
            tree.insert(USE_FINDINGS, Kind::Blob, blob);
        }
        if let Some(blob) = walked_tests {
            tree.insert(WALKED_TESTS, Kind::Blob, blob);
        }
        if let Some((_, reached)) = reached_files {
            tree.insert(REACHED_FILES, Kind::Tree, reached);
        }
        if let Some((_, blob)) = checked_laws {
            tree.insert(CHECKED_LAWS, Kind::Blob, blob);
        }
        for (name, part, _) in &stored {
            tree.insert(name.clone(), Kind::Blob, part.id);
        }
        let root = batch.write_tree(&tree).map_err(not_stored)?;
        batch.finish().map_err(not_stored)?;
        self.count(|work| {
            work.encoded_parts = stored
                .iter()
                .filter(|(.., encoded)| *encoded)
                .map(|(name, ..)| {
                    part_file(name)
                        .and_then(|named| owners.iter().map(|(file_id, _)| **file_id).find(|id| id.as_u64() == named))
                        .map_or(Part::Shared, Part::File)
                })
                .chain([Part::State])
                .chain((!references_held).then_some(Part::References))
                .chain((hosted_bytes > 0).then_some(Part::Hosted))
                .collect();
        });
        *last = stored.into_iter().map(|(name, part, _)| (name, part)).collect();
        *stored_references = Some(StoredReferences { id: references_id, graphs: references.map(Shared::clone) });
        *queries = Some(StoredQueries {
            objects: objects.clone(),
            effects,
            effect_groups,
            reach,
            use_findings,
            reached_files,
            summaries: (summaries_tree, summaries_held),
            ahead: AnswersAhead::default(),
        });

        Ok(root)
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
        match StoredAnalysis::read(objects, root, key) {
            Some(stored) => self.take(stored, hosts, folders),
            None => Ok(false),
        }
    }

    /// Takes `stored` as the state the service's last analysis left, as [`Self::restore`] says, with the database the
    /// service was made with. Returns whether it took it.
    ///
    /// # Errors
    ///
    /// Returns the errors [`Self::restore`] returns.
    pub fn take(
        &mut self,
        stored: StoredAnalysis,
        hosts: Option<&[u8]>,
        folders: &CanonicalFolders,
    ) -> Result<bool, OrchestratorError> {
        let StoredAnalysis {
            objects,
            tree,
            key,
            state,
            references: (references_id, references),
            codebase,
            prelude_entries,
            rest: stored_rest,
            parts: stored,
            file_states,
            hosted_files,
            hosted_parts,
            ahead,
        } = stored;
        let (objects, key) = (&objects, key.as_slice());
        let hosted_alone = state.hosted_alone.map(Cow::into_owned);
        if hosted_alone.is_some() && hosted_alone.as_deref() != hosts {
            return Ok(false);
        }
        let project = hosts.and_then(|hosts| {
            let bytes = objects.read_blob(tree.get(HOSTED)?.1).ok()?;
            let encoded = bytes.strip_prefix(key)?.strip_prefix(hosts)?;

            decode_part::<HostedProject<'static>>(encoded.to_vec()).ok()
        });
        let Some(summaries) = tree.get(EFFECT_SUMMARIES).and_then(|(_, id)| {
            let named = objects.read_tree(id).ok()?;

            Some((id, named.iter().map(|(_, _, blob)| blob).collect::<HashSet<ObjectId>>()))
        }) else {
            return Ok(false);
        };
        let effects = state.effects.zip(tree.get(EFFECTS)).map(|(name, (_, blob))| (ObjectId::from_bytes(name), blob));
        let effect_groups = tree.get(EFFECT_GROUPS).map(|(_, blob)| blob);
        let reach = state.reach.zip(tree.get(REACH)).map(|(name, (_, blob))| (ObjectId::from_bytes(name), blob));
        let use_findings =
            state.use_findings.zip(tree.get(USE_FINDINGS)).map(|(name, (_, blob))| (ObjectId::from_bytes(name), blob));
        let reached_files = state
            .reached_files
            .zip(tree.get(REACHED_FILES))
            .map(|(name, (_, reached))| (ObjectId::from_bytes(name), reached));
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
        let behind: HashSet<FileId> = match tree.get(HOSTED_STALE) {
            Some((_, id)) => {
                let Some(Ok(behind)) = objects.read_blob(id).ok().map(decode_part::<Vec<FileId>>) else {
                    return Ok(false);
                };

                behind.into_iter().collect()
            }
            None => HashSet::default(),
        };
        *self.kept_hosted.get_mut().unwrap_or_else(PoisonError::into_inner) =
            tree.get(HOSTED).filter(|_| hosts.is_none()).and_then(|(_, id)| {
                let bytes = objects.read_blob(id).ok()?;

                Some((bytes.strip_prefix(key)?.to_vec(), behind.clone()))
            });
        self.stale_hosted = if project.is_some() { behind } else { HashSet::default() };
        self.hosted = project.map(|project| HostedLayer { files: hosted_files, parts: hosted_parts, project });
        self.plain = None;
        self.last_change = None;
        self.forget_walk();
        *self.walked_before.get_mut().unwrap_or_else(PoisonError::into_inner) =
            tree.get(WALKED_TESTS).map(|(_, id)| WalkedBefore {
                walk: LastWalk::Stored(id),
                changed: state.changed_since_walk.into_iter().collect(),
            });
        self.hosted_alone = hosted_alone;
        self.file_states = file_states;
        self.prelude_entries = prelude_entries;
        *self.stored_rest.get_mut().unwrap_or_else(PoisonError::into_inner) = Some(stored_rest);
        self.take_codebase(codebase);
        self.effects.take();
        *self.queries.get_mut().unwrap_or_else(PoisonError::into_inner) = Some(StoredQueries {
            objects: objects.clone(),
            effects,
            effect_groups,
            reach,
            use_findings,
            reached_files,
            summaries,
            ahead,
        });
        self.use_findings = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reach = None;
            self.reached_files = None;
            self.checked_laws = tree.get(CHECKED_LAWS).map_or_else(compile::LawChecks::default, |(_, blob)| {
                compile::LawChecks::stored(objects, blob, state.checked_laws.map(ObjectId::from_bytes))
            });
        }
        *self.stored.get_mut().unwrap_or_else(PoisonError::into_inner) = stored;
        self.native_symbol_references = Shared::new(references.native.into_owned());
        self.external_symbol_references = Shared::new(references.external.into_owned());
        self.late_symbol_references = Shared::new(references.late.into_owned());
        *self.stored_references.get_mut().unwrap_or_else(PoisonError::into_inner) = Some(StoredReferences {
            id: references_id,
            graphs: [
                Shared::clone(&self.native_symbol_references),
                Shared::clone(&self.external_symbol_references),
                Shared::clone(&self.late_symbol_references),
            ],
        });
        self.pass_reads = state.pass_reads.into_owned();
        self.codebase_issues = state.codebase_issues.into_owned();
        self.lifecycle_issues = state.lifecycle_issues.into_owned();
        self.before_issues = state.before_issues.into_owned();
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
    /// analysis without the hosts under it analyzes with the hosts alone, the passes included, and each later call
    /// rechecks only what changed since it. The recheck classifies each vendor file with `folders`, the run's real paths.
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
        self.forget_walk();
        if !self.initialized {
            self.hosted_alone = Some(hosts);

            return self.analyze();
        }
        if self.hosted_alone.is_some() {
            self.codebase_scan_plan = self
                .plugin_registry
                .external_codebase_scan_plan()
                .map_err(mago_analyzer::error::AnalysisError::from)?
                .map(Arc::new);
            let pass = self.recheck(None, &HashSet::default(), None, folders)?;

            return Ok(self.checked(pass));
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
            codebase: self.shared_codebase(),
            prelude_entries: std::mem::replace(
                &mut self.prelude_entries,
                Arc::new(CodebaseMetadata::default().shared_entries()),
            ),
            native_symbol_references: std::mem::take(&mut self.native_symbol_references),
            external_symbol_references: std::mem::take(&mut self.external_symbol_references),
            late_symbol_references: std::mem::take(&mut self.late_symbol_references),
            pass_reads: std::mem::take(&mut self.pass_reads),
            codebase_issues: std::mem::take(&mut self.codebase_issues),
            lifecycle_issues: std::mem::take(&mut self.lifecycle_issues),
            before_issues: std::mem::take(&mut self.before_issues),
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
        #[cfg(not(target_arch = "wasm32"))]
        let checked_laws = std::mem::take(&mut self.checked_laws);
        let mut again = std::mem::take(&mut self.analyzed_files);
        let pass = match hosted {
            Some(hosted) => {
                let change = change.unwrap_or_default();
                again.extend(std::mem::take(&mut self.stale_hosted));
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
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.checked_laws = checked_laws;
            self.checked_laws.forget(&self.analyzed_files, &again);
        }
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
                Arc::make_mut(&mut self.codebase).remove_entries_by_keys(&state.entry_keys);
                joined.push(part);
            }
        }
        let HostedProject {
            autoloaded: _,
            references,
            pass_reads,
            codebase_issues,
            lifecycle_issues,
            before_issues,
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
            let codebase = Arc::make_mut(&mut self.codebase);
            for part in &joined {
                codebase.mark_entries_written(part);
            }
            codebase.join(joined.into_iter().map(|part| Box::new(part).into_joined()));
            codebase.populate_derived_maps();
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
        self.before_issues = or_plain(before_issues, &plain.before_issues);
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

    /// Gives each method of the populated `codebase` that takes its return from its body, unless a file of `skipped`
    /// declares it, the return it declares, which the analysis then replaces with what its body returns, as an
    /// analysis from scratch does: a file `scanned` gave it just now, and any other file's comes from its last scan.
    fn declare_body_returns(
        &mut self,
        codebase: &mut CodebaseMetadata,
        scanned: impl Fn(&FileId) -> bool,
        skipped: &HashSet<FileId>,
    ) {
        // A method this pass neither wrote nor analyzes again keeps the return it has, and the one it declares. An entry
        // the pass removed is one it wrote.
        let analyzed_again = self
            .file_states
            .iter()
            .filter(|(file_id, _)| !scanned(file_id) && !skipped.contains(*file_id))
            .flat_map(|(_, state)| &state.entry_keys.function_like_keys);
        let keys: HashSet<(Word, Word)> =
            codebase.written_function_likes().iter().chain(analyzed_again).copied().collect();
        for key in keys {
            let Some(method) = codebase.function_likes.get(&key).filter(|method| method.return_from_body.is_some())
            else {
                self.declared_returns.remove(&key);
                continue;
            };
            let file_id = method.span.file_id;
            if skipped.contains(&file_id) {
                continue;
            }

            if scanned(&file_id) {
                self.declared_returns.insert(key, method.return_type_metadata.clone());
            } else if let Some(declared) = self.declared_returns.get(&key)
                && method.return_type_metadata != *declared
                && let Some(method) = codebase.function_likes.get_mut(&key)
            {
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

    /// Lowers only `files` in the next [`Self::compile`], or every PHP# file of the workspace with `None`. A file
    /// outside them stays in the analysis and is never lowered, kept or written.
    pub fn set_lowering_files(&mut self, files: Option<HashSet<FileId>>) {
        self.lowering_files = files;
    }

    /// The files the last pass analyzed.
    #[must_use]
    pub fn analyzed_files(&self) -> &HashSet<FileId> {
        &self.analyzed_files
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

    /// [`Self::codebase`], which a thread of its own may hold.
    #[must_use]
    pub fn shared_codebase(&self) -> Arc<CodebaseMetadata> {
        Arc::clone(&self.codebase)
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

    /// The parts of [`Self::symbol_references`], which a thread of its own may hold.
    #[must_use]
    pub fn shared_symbol_references(&self) -> [Shared<SymbolReferences>; 3] {
        [&self.native_symbol_references, &self.external_symbol_references, &self.late_symbol_references]
            .map(Shared::clone)
    }

    /// What each test of the last analysis reaches, worked out by the first caller. A caller on one of rayon's threads
    /// would keep [`Self::walk_tests_ahead`] from that thread while it waits for it, so none calls it there.
    pub fn walked_tests(&self) -> &Walked {
        self.walked.get_or_init(|| match self.walk_before() {
            Some((walked, 0)) => walked,
            Some((kept, _)) => walk_other_tests(&self.codebase, self.symbol_references(), kept),
            None => walk_tests(&self.codebase, self.symbol_references()),
        })
    }

    /// What holds [`Self::walked_tests`] once a caller worked them out, for a thread that outlives this borrow.
    #[must_use]
    pub fn shared_walk(&self) -> Arc<OnceLock<Walked>> {
        Arc::clone(&self.walked)
    }

    /// Starts to work out [`Self::walked_tests`] on threads of its own, with a stack of `stack_size` bytes each, while the
    /// caller goes on. On the threads the caller uses, the caller would take tests to walk whenever it waits for one.
    pub fn walk_tests_ahead(&self, stack_size: usize) {
        // An edit whose bodies no test reaches leaves each test what it reached.
        let (kept, classes) = match self.walk_before() {
            Some((walked, 0)) => {
                self.walked.get_or_init(|| walked);
                return;
            }
            Some((kept, classes)) => (kept, classes),
            None => (Walked::default(), usize::MAX),
        };
        let walked = Arc::clone(&self.walked);
        let codebase = self.shared_codebase();
        let references = self.shared_symbol_references();
        // Without the thread, the first caller works it out.
        let started = std::thread::Builder::new().name("tests".to_owned()).stack_size(stack_size).spawn(move || {
            let [native, external, late] = &references;
            let walk = || walk_other_tests(&codebase, SymbolReferenceParts::new(native, external, late), kept);
            let threads = rayon::ThreadPoolBuilder::new()
                .num_threads(rayon::current_num_threads().min(classes.saturating_add(1)))
                .stack_size(stack_size)
                .thread_name(|at| format!("tests {at}"))
                .build();
            walked.get_or_init(|| match threads {
                Ok(threads) => threads.install(walk),
                Err(_) => walk(),
            });
        });
        self.walks_ahead.store(started.is_ok(), Relaxed);
    }

    /// What the tests of the last analysis reach, when a caller asked for it.
    fn finished_walk(&self) -> Option<&Walked> {
        if self.walks_ahead.load(Relaxed) { Some(self.walked.wait()) } else { self.walked.get() }
    }

    /// What the last walk before the last analysis found that still holds, and how many test classes there are beside it.
    fn walk_before(&self) -> Option<(Walked, usize)> {
        let WalkedBefore { walk, changed } =
            self.walked_before.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        let mut walked = match walk {
            LastWalk::Held(walked) => *walked,
            LastWalk::Stored(id) => {
                let store = self.queries.lock().unwrap_or_else(PoisonError::into_inner);

                store.as_ref()?.read(id)?
            }
        };
        let forgotten = walked.forget_changed(&changed);

        Some((walked, forgotten))
    }

    /// Makes the walk of the last analysis the one before, as another analysis starts.
    fn leave_walk(&mut self) {
        let walked = std::mem::take(&mut self.walked);
        *self.walks_ahead.get_mut() = false;
        if let Some(walked) = walked.get() {
            *self.walked_before.get_mut().unwrap_or_else(PoisonError::into_inner) =
                Some(WalkedBefore { walk: LastWalk::Held(Box::new(walked.clone())), changed: HashSet::default() });
        }
    }

    /// Drops what earlier walks found, since more than bodies may have changed.
    fn forget_walk(&mut self) {
        self.walked = Arc::default();
        *self.walks_ahead.get_mut() = false;
        *self.walked_before.get_mut().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Makes the recheck after a [`Self::restore`] that finds no changed file do no work, without extension hosts,
    /// which have nothing to be sent. Only a caller that reads the restored analysis as it is may ask for it: a test's
    /// hash needs the references the recheck builds again.
    pub fn keep_restored_analysis(&mut self) {
        self.codebase_scan_unsent &= self.codebase_scan_plan.is_some();
    }

    /// What each PHP# call written in the file `file_id` runs, by the call's range in order, as its last analysis
    /// resolved it. A law the file's type owes for its `==` stands past the file's source, so its calls are none.
    pub fn call_targets(&self, file_id: FileId) -> impl Iterator<Item = ((u32, u32), &[CallTarget])> {
        let written = self.database.get(&file_id).map_or(0, |file| file.sharp_source().len());

        self.file_states
            .get(&file_id)
            .into_iter()
            .flat_map(|state| state.call_targets.iter().map(|(range, targets)| (*range, &**targets)))
            .filter(move |((start, _), _)| (*start as usize) < written)
    }

    /// The ranges of the file `file_id` whose name resolves to the class `name`, written as PHP writes it.
    #[must_use]
    pub fn name_references(&self, file_id: FileId, name: &[u8]) -> Vec<(u32, u32)> {
        let Ok(file) = self.database.get(&file_id) else {
            return Vec::new();
        };

        let arena = LocalArena::new();
        let program = parse_file_with_settings(&arena, &file, self.parser_settings);
        let resolved_names = NameResolver::new(&arena).resolve_in(
            program,
            &self.namespace_classes,
            &self.changing_members,
            &self.extern_namespaces,
        );

        let mut references = resolved_names.references_to(name, None);
        // A PHP# `List<string>` names no class, so the places that write such a type are read from the code's types.
        if let Some(written) = name.strip_prefix(b"Sharp\\")
            && built_in_generic_arity(written).is_some()
        {
            references.extend(Node::Program(program).filter_map(|node| match node {
                Node::Hint(Hint::Generic(generic)) if generic.name.value == written => {
                    Some((generic.name.span.start.offset, generic.name.span.end.offset))
                }
                _ => None,
            }));
        }
        references.retain(|(start, _)| program.writes(*start));

        references
    }

    /// Whether the last analysis of the file `file_id` found that it doesn't parse.
    #[must_use]
    pub fn parse_failed(&self, file_id: FileId) -> bool {
        self.file_states.get(&file_id).is_some_and(|state| !state.parse_issues.is_empty())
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
        self.issues_over(None)
    }

    /// Every issue of the analysis the service holds, with what `hosted`, the analysis with the extension hosts read
    /// beside it and not yet laid over it, gave in its place.
    fn issues_over(&self, hosted: Option<&HostedLayer>) -> IssueCollection {
        let project = hosted.map(|hosted| &hosted.project);
        let mut states: Vec<(FileId, &FileState)> =
            self.file_states.iter().map(|(file_id, state)| (*file_id, &**state)).collect();
        states.extend(
            project.into_iter().flat_map(|project| &project.files).map(|(file_id, state, _)| (*file_id, &**state)),
        );
        states.sort_unstable_by_key(|(file_id, _)| *file_id);

        let mut issues = IssueCollection::default();
        let codebase_issues = project.and_then(|project| project.codebase_issues.as_deref());
        let lifecycle_issues = project.and_then(|project| project.lifecycle_issues.as_deref());
        let before_issues = project.and_then(|project| project.before_issues.as_deref());
        issues.extend(codebase_issues.unwrap_or(&self.codebase_issues).iter().cloned());
        issues.extend(lifecycle_issues.unwrap_or(&self.lifecycle_issues).iter().cloned());
        issues.extend(before_issues.unwrap_or(&self.before_issues).iter().cloned());
        for (file_id, state) in states {
            let file = hosted.and_then(|hosted| hosted.files.get(&file_id));
            let analysis = file.and_then(|file| file.analysis_issues.as_ref());
            let codebase = file.and_then(|file| file.codebase_issues.as_ref());

            let analysis = analysis.unwrap_or(&state.analysis_issues);
            issues.extend(Effects::beside(analysis, &state.project_issues).cloned());
            issues.extend(state.project_issues.iter().cloned());
            issues.extend(codebase.unwrap_or(&state.codebase_issues).iter().cloned());
        }

        self.refused_in_sharp(issues)
    }

    fn refused_in_sharp(&self, issues: IssueCollection) -> IssueCollection {
        let is_sharp = |id| self.database.get(&id).is_ok_and(|file| Dialect::of(&file).is_sharp());

        refuse_sharp_issues(issues, is_sharp, is_gone_from_sharp)
    }

    /// Caches each analyzed file's effect summaries, writing each only where their blob's ID changed, after a pass
    /// that analyzed, which every such pass calls, and drops the effects solve unless the analysis keeps its name.
    fn store_effect_summaries(&mut self, summaries: HashMap<FileId, Vec<EffectSummary>>) {
        let summaries: Vec<(FileId, EffectSummaries)> = summaries
            .into_iter()
            .collect::<Vec<_>>()
            .into_par_iter()
            .map(|(file_id, summaries)| (file_id, EffectSummaries::of(summaries)))
            .collect();
        for (file_id, file_summaries) in summaries {
            if let Some(state) = self.file_states.get_mut(&file_id) {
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
            self.library.as_ref().map_or_else(|| ObjectId::of_blob(&summaries_blob(&[])), |library| library.summaries)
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
        self.count(|work| work.declarations_names += 1);
        let library = self.library.as_ref().map(|library| &library.metadata.file_signatures);
        let mut declaring: Vec<FileId> = self
            .codebase
            .file_signatures
            .keys()
            .filter(|file_id| library.is_none_or(|held| !held.contains_key(*file_id)))
            .copied()
            .collect();
        declaring.sort_unstable();
        let mut bytes = Vec::with_capacity(declaring.len() * 24 + 32);
        for file_id in declaring {
            bytes.extend(file_id.as_u64().to_le_bytes());
            bytes.extend(self.file_declarations(&file_id).unwrap_or_default());
        }
        bytes.extend(self.library_declarations().as_bytes());

        ObjectId::of_blob(&bytes)
    }

    /// The hash of what the file `file_id` declares, when the codebase holds its signature: a built-in file, which has no
    /// state, gives it from its signature.
    fn file_declarations(&self, file_id: &FileId) -> Option<[u8; 16]> {
        self.file_states
            .get(file_id)
            .and_then(|state| Some(state.declarations.as_ref()?.hash))
            .or_else(|| self.codebase.get_file_signature(file_id).map(unit::declarations_hash))
    }

    /// The ID of the blob of the declarations of each file of the standard library's codex, in file order, which the
    /// release wrote into the codex and no edit changes while the codex is loaded: the empty blob's with no codex.
    fn library_declarations(&self) -> ObjectId {
        self.library.as_ref().map_or_else(|| ObjectId::of_blob(&[]), |library| library.declarations)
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
        T: StoredAnswer + 'static,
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
    /// the files it skipped, and the too-wide and unused-class errors over every file's uses. Each file keeps the issues reported in it, and an issue in no file joins the lifecycle issues. Only the
    /// analysis without the extension hosts runs them: the hosts' analysis takes their issues from it, spec section 27.
    fn check_project(&mut self) {
        let declarations = self.declarations_name();
        let test_files = self.test_files();
        let (solved, held) = rayon::join(
            || self.effects_over(declarations).issues(&self.codebase),
            || {
                self.answered(
                    declarations,
                    self.use_findings.as_ref(),
                    |store| store.use_findings,
                    file_ids(&test_files),
                    || {
                        self.count(|work| work.use_checks += 1);
                        rayon::join(
                            || too_wide_members(&self.codebase, self.symbol_references(), &test_files),
                            || unused_classes(&self.codebase, self.symbol_references(), &test_files),
                        )
                    },
                )
            },
        );
        let (too_wide, unused) = &*held.answer;
        let mut too_wide = too_wide.issues(&self.codebase);
        too_wide.extend(unused.issues(&self.codebase));
        self.use_findings = Some(held);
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

    /// Keeps what each file this run analyzed gave the lowering, which holds the file's call targets.
    fn store_lowering_inputs(&mut self, lowering_inputs: HashMap<FileId, (LoweringInput, bool)>) {
        for (file_id, (input, reaches_extension)) in lowering_inputs {
            if let Some(state) = self.file_states.get_mut(&file_id) {
                state.lowering_input = Some(input);
                state.call_targets = CallTargets::default();
                state.reaches_extension = reaches_extension;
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
        if held.declarations != state.declarations {
            held.declarations = state.declarations;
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
        self.forget_walk();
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
            self.prelude_entries = Arc::new(codebase.shared_entries());
            self.take_codebase(codebase);
            self.native_symbol_references = Shared::new(native_symbol_references);
            self.external_symbol_references = Shared::default();
            self.late_symbol_references = Shared::default();
            self.initialized = true;
            return Ok(Pass::Done(AnalysisResult::new(SymbolReferences::new())));
        }

        let parser_settings = self.parser_settings;
        let php_version = self.settings.version;
        let plain_uses = self.settings.plain_uses;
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

            threads::spread(files.len(), || {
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
                                        plain_uses,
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
            })
        };
        // The prelude decodes while the files scan, so no copy of it outlives an analysis.
        let base = || {
            let (mut codebase, references) = (self.prelude)();
            let entries = codebase.shared_entries();
            if let Some(library) = &self.library {
                codebase.extend(library.metadata.clone());
                for file in
                    self.database.files().filter(|file| file.is_standard_library && file.file_type == FileType::Builtin)
                {
                    codebase.name_file(file.id, &file.name);
                }
            }
            // The population after it reads each of them.
            codebase.decode_entries();

            (codebase, references, entries)
        };
        let ((mut merged_codebase, mut symbol_references, prelude_entries), scans) =
            rayon::join(base, || scan_files(source_files));
        self.prelude_entries = Arc::new(prelude_entries);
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
        // every PHP# file, so each is scanned again against them. The merged codebase holds the prelude's built-ins, whose
        // extension a line can name, and the standard library.
        let extern_scans: Vec<&CodebaseMetadata> = per_file_results
            .iter()
            .map(|(_, _, metadata, _, _)| metadata)
            .chain(std::iter::once(&merged_codebase))
            .collect();
        self.extern_namespaces = ExternNamespaces::new(extern_namespace_classes(&extern_scans));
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
        let owned: Vec<_> = per_file_results
            .into_par_iter()
            .map(|(file, content_hash, metadata, _, named)| {
                let declared_keys = metadata.extract_owned_keys(&metadata);
                let declared = declared_in(&metadata);
                let bounds = named_in_bounds(&metadata);

                (metadata, (file.id, content_hash, declared_keys, named, declared, bounds))
            })
            .collect();
        let staged: Vec<_> = owned
            .into_iter()
            .map(|(metadata, staged)| {
                merged_codebase.extend(metadata);

                staged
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
                    declarations: merged_codebase.get_file_signature(&file_id).map(FileDeclarations::of),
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
            before_issues,
            per_file_effect_summaries,
            per_file_package_errors,
            lowering_inputs,
        } = self.run_analyzer_selective(
            &mut merged_codebase,
            symbol_references,
            &self.settings,
            &HashSet::default(),
            &[],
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
        if let Some(before_issues) = before_issues {
            self.before_issues = before_issues;
        }

        for (file_id, issues) in per_file_issues {
            if let Some(state) = self.file_states.get_mut(&file_id) {
                state.unreconciled_analysis_issues = issues.clone();
                state.analysis_issues = issues;
                state.late_symbol_references =
                    late_symbol_references_by_file.get(&file_id).cloned().unwrap_or_default();
                state.reads = reads_by_file.remove(&file_id).unwrap_or_default();
            }
        }
        self.store_lowering_inputs(lowering_inputs);
        self.store_effect_summaries(per_file_effect_summaries);
        self.store_package_errors(per_file_package_errors);
        self.store_parse_issues(per_file_parse_issues);
        self.store_call_targets(per_file_call_targets);

        self.take_codebase(merged_codebase);
        self.refresh_late_reference_issues();
        self.initialized = true;

        Ok(Pass::Analyzed(analysis_result))
    }

    /// Scans again each of `files` that names a class-like [`Self::namespace_classes`] holds, and every PHP# file when
    /// a `.sharp` file gives a library's classes a namespace, so each of their names resolves against those classes.
    fn rescan(&self, files: &mut [FileScan]) -> Result<(), ExternalAnalyzerError> {
        let namespace_classes = &self.namespace_classes;
        let extern_namespaces = &self.extern_namespaces;
        threads::spread(files.len(), || {
            files
                .par_iter_mut()
                .filter(|(file, _, _, _, named)| {
                    named.iter().any(|name| namespace_classes.contains(name.as_bytes()))
                        || (!extern_namespaces.is_empty() && is_sharp_name(&file.name))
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
                        self.settings.plain_uses,
                    )?;
                    arena.reset();

                    Ok(())
                })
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
                    self.settings.plain_uses,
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
        self.leave_walk();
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
        let plain_uses = self.settings.plain_uses;
        let codebase_scan_plan = self.codebase_scan_plan.clone();
        let reach = self.autoloader.is_some();
        let scan =
            |files: Vec<&Arc<File>>, namespace_classes: &NamespaceClasses, extern_namespaces: &ExternNamespaces| {
                threads::spread(files.len(), || {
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
                                plain_uses,
                            )?;

                            arena.reset();

                            Ok(((file.id, metadata, codebase_scan, named), reached))
                        })
                        .collect::<Result<Vec<_>, mago_analyzer::external::ExternalAnalyzerError>>()
                        .map_err(mago_analyzer::error::AnalysisError::from)
                })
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
        // A file that declares a class-like name an edit or a removal gave up is scanned again, so the codebase holds
        // its declaration as a first build does. Only such a save reads what every file declares.
        let lowercase = |name: &mago_word::Word| mago_word::ascii_lowercase_word(name.as_bytes());
        let mut given_up = WordSet::default();
        for ((file_id, metadata, _, _), _) in &scans {
            if let Some(state) = self.file_states.get(file_id) {
                let declared: WordSet = declared_in(metadata).iter().map(|(name, _)| lowercase(name)).collect();
                let names = state.entry_keys.class_like_names.iter().map(lowercase);
                given_up.extend(names.filter(|name| !declared.contains(name)));
            }
        }
        for (_, state) in self.file_states.iter().filter(|(file_id, _)| !current_file_ids.contains(file_id)) {
            given_up.extend(state.entry_keys.class_like_names.iter().map(lowercase));
        }
        if !given_up.is_empty() {
            naming_removed.extend(unchanged_file_ids.iter().copied().filter(|file_id| {
                self.file_states.get(file_id).is_some_and(|state| {
                    state.declared_class_likes.iter().any(|(name, _)| given_up.contains(&lowercase(name)))
                })
            }));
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
                source_files.iter().filter(|file| is_sharp_name(&file.name)).map(|file| file.id).collect();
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
            let mut scan = CodebaseMetadata::clone(&self.codebase);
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
            // A name no file declares is referenced in lowercase, as a plain PHP class is found in any case, so a
            // declaration added or removed changes its lowercase name too, and the name of each namespace it is in,
            // which a file may have read as a class that didn't exist.
            let declarations = |signatures: &CodebaseMetadata| -> HashSet<(mago_word::Word, bool)> {
                let nodes = signatures.file_signatures.values().flat_map(|file| &file.ast_nodes);

                nodes.map(|node| (node.name, node.is_function)).collect()
            };
            let (before, after) = (declarations(&old_sigs), declarations(&new_sigs));
            diff.extend(CodebaseDiff::new().with_changed(before.symmetric_difference(&after).flat_map(
                |(name, is_function)| {
                    let bytes = name.as_bytes();
                    let namespaces = (0..bytes.len()).filter(|end| bytes[*end] == b'\\').map(|end| &bytes[..end]);

                    namespaces
                        .chain((!is_function).then_some(bytes))
                        .map(|name| (mago_word::ascii_lowercase_word(name), mago_word::empty_word()))
                        .collect::<Vec<_>>()
                },
            )));
            diff
        };

        // A module serves the files of its namespace and of each namespace below it, and the analyzer reads every module
        // beside each module, spec section 32, so a module that changed, before or after, re-analyzes those files.
        // The files whose modules say what they said and stand somewhere else.
        let mut moved_modules: HashSet<FileId> = HashSet::default();
        // The names each binding that changed answers, before and after, in modules that are otherwise as they were.
        let mut changed_bindings = WordSet::default();
        let mut changed_module_namespaces: WordSet = new_file_scans
            .iter()
            .flat_map(|(file_id, metadata)| {
                let before = self.file_states.get(file_id).map_or(&[][..], |state| &state.entry_keys.modules);
                let changed = before.len() != metadata.modules.len()
                    || before.iter().zip(&metadata.modules).any(|(before, after)| !before.has_the_header_of(after));
                if !changed && before != metadata.modules {
                    moved_modules.insert(*file_id);
                    for (before, after) in before.iter().zip(&metadata.modules) {
                        let unmatched = |binding: &&BindingMetadata, others: &[BindingMetadata]| {
                            !others.iter().any(|other| binding.says_what(other))
                        };
                        changed_bindings.extend(
                            before
                                .bindings
                                .iter()
                                .filter(|binding| unmatched(binding, &after.bindings))
                                .chain(after.bindings.iter().filter(|binding| unmatched(binding, &before.bindings)))
                                .flat_map(mago_analyzer::answered_names),
                        );
                    }
                }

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
        let carries = carried.is_some();
        if let Some(carried) = carried {
            diff.extend(carried.diff);
            changed_module_namespaces.extend(carried.modules);
            changed_bindings.extend(carried.bindings);
        }
        let changed = CodebaseDiff::new().with_changed(diff.get_changed().iter().copied());
        let changed_modules = changed_module_namespaces.clone();
        let pass_bindings = changed_bindings.clone();

        let body_only = diff.get_changed().is_empty()
            && deleted_count == 0
            && changed_module_namespaces.is_empty()
            && changed_bindings.is_empty();
        // A class-like no signature holds, as an event or a case that carries data, may have changed beside its bodies.
        let in_signature = |(file_id, metadata): &(FileId, CodebaseMetadata)| {
            let signature = metadata.file_signatures.get(file_id);
            let is_declared = |name: &Word| {
                signature.is_some_and(|signature| signature.ast_nodes.iter().any(|node| node.name == *name))
            };

            metadata.class_likes.keys().all(is_declared)
        };
        let is_patch = |(file_id, _): &(FileId, CodebaseMetadata)| {
            self.database.get(file_id).is_ok_and(|file| file.file_type.is_patch())
        };
        if body_only
            && !carries
            && renamed.is_empty()
            && refined.is_empty()
            && new_file_scans.iter().all(|scan| in_signature(scan) && !is_patch(scan))
        {
            if let Some(before) = self.walked_before.get_mut().unwrap_or_else(PoisonError::into_inner) {
                before.changed.extend(new_file_scans.iter().map(|(file_id, _)| *file_id));
            }
        } else {
            self.forget_walk();
        }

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
            let mut merged_codebase = Arc::unwrap_or_clone(std::mem::take(&mut self.codebase));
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
                before_issues,
                per_file_effect_summaries,
                per_file_package_errors,
                lowering_inputs,
            } = self.run_analyzer_selective(
                &mut merged_codebase,
                symbol_references,
                &self.settings,
                &files_to_skip,
                &[],
                self.keeps_lowering_inputs,
            )?;
            self.take_pass_reads(pass_reads, files_to_skip.is_empty());
            self.class_logs.extend(class_logs);
            self.analyzed_files = per_file_issues.keys().copied().collect();
            self.last_change =
                Some(PassChange { deleted, diff: changed, modules: changed_modules, bindings: pass_bindings });
            #[cfg(not(target_arch = "wasm32"))]
            self.forget_checked_laws();
            let previous_external = std::mem::take(&mut self.external_symbol_references);
            let previous_late = std::mem::take(&mut self.late_symbol_references);
            let graphs = || {
                [
                    kept_when_equal(previous_native_symbol_references, native_symbol_references),
                    kept_when_equal(previous_external, external_symbol_references),
                    kept_when_equal(previous_late, late_symbol_references),
                ]
            };
            // The graphs are compared while the rest of the state is taken.
            let (graphs, ()) = rayon::join(graphs, || {
                self.lifecycle_issues = after_round(
                    std::mem::take(&mut self.lifecycle_issues),
                    std::mem::take(&mut analysis_result.issues),
                    &snapshots,
                );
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
                if let Some(before_issues) = before_issues {
                    self.before_issues = before_issues;
                }

                for file_id in re_analyzed_unchanged {
                    if let Some(issues) = per_file_issues.remove(&file_id)
                        && let Some(state) = self.file_states.get_mut(&file_id)
                    {
                        let late_symbol_references =
                            late_symbol_references_by_file.remove(&file_id).unwrap_or_default();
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
                            declarations: merged_codebase.get_file_signature(&file_id).map(FileDeclarations::of),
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
                self.store_lowering_inputs(lowering_inputs);

                self.take_codebase(merged_codebase);
            });
            [self.native_symbol_references, self.external_symbol_references, self.late_symbol_references] = graphs;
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

        let mut merged_codebase = Arc::unwrap_or_clone(std::mem::take(&mut self.codebase));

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
        let mut safe_symbol_members = std::mem::take(&mut merged_codebase.safe_symbol_members).into_inner();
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
        populated_symbols.extend(invalid_symbols.iter().copied());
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
                            .get(symbol)
                            .is_some_and(|method| method.return_from_body.is_some())
                            || change_fingerprint(**symbol, &merged_codebase, &session) != **answer
                    })
                    .map(|(symbol, _)| *symbol),
            )
            .collect();
        // A subclass checks its own declaration against the constructor it inherits, which changes apart from the class.
        let reconstructed: WordSet = diff
            .get_changed()
            .iter()
            .filter(|(class, member)| {
                member.as_bytes() == b"__construct" && !diff.get_changed().contains(&(*class, mago_word::empty_word()))
            })
            .map(|(class, _)| merged_codebase.class_key(*class))
            .collect();
        let subclasses = merged_codebase
            .class_likes
            .values()
            .filter(|class| {
                !reconstructed.is_empty()
                    && class
                        .all_parent_classes
                        .iter()
                        .chain(&class.used_traits)
                        .any(|parent| reconstructed.contains(parent))
            })
            .map(|class| ReferenceOrigin::Symbol((class.name, mago_word::empty_word())));
        let readers_of_changed: HashSet<ReferenceOrigin> = changed_symbols
            .iter()
            .flat_map(|symbol| previous_native_symbol_references.referrers_of(symbol))
            .chain(
                previous_native_symbol_references
                    .member_reads_of(&changed_symbols)
                    .map(|(reader, _)| ReferenceOrigin::Symbol(reader)),
            )
            .chain(diff.get_changed().iter().map(|symbol| ReferenceOrigin::Symbol(*symbol)))
            .chain(subclasses)
            .collect();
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
        // Spec section 35: the app's module binds `List<Migration>` to the classes of `app/Migrations/`, which no read of
        // the module's names before the class exists, so a migration declared, changed or removed reads again each module.
        let migrations_changed = dirty_symbols.iter().any(|(symbol, _)| {
            merged_codebase
                .get_class_like(*symbol)
                .and_then(|class| merged_codebase.file_name(class.span.file_id))
                .is_some_and(|file| file.as_bytes().starts_with(b"app/Migrations/"))
        });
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
            .chain(self.pass_reads.after_analysis.listings.keys())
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
            .chain(self.pass_reads.after_analysis.symbols.keys())
            .copied()
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|read| (read, read_answer(read, &merged_codebase, &session)))
            .collect();
        let symbol_answered_apart = |(read, answer): (&SymbolRead, &u64)| symbol_answers.get(read) != Some(answer);
        // Every file counts the project-level hooks' reads as its own, so a change to one runs every file again, and
        // the after-analysis hooks report each file again.
        let extension_read_changed =
            pass_reads.symbols.iter().any(symbol_answered_apart) || pass_reads.listings.iter().any(answered_apart);
        // An after-analysis hook reports again only on the files it is handed, so once what such a hook read changes, the
        // files it reported on are analyzed again, and keep an error only while the hook reports it.
        let after_analysis = &self.pass_reads.after_analysis;
        let reported_on: HashSet<FileId> = if after_analysis.symbols.iter().any(symbol_answered_apart)
            || after_analysis.listings.iter().any(answered_apart)
        {
            self.lifecycle_issues.iter().filter_map(|issue| issue.primary_span()).map(|span| span.file_id).collect()
        } else {
            HashSet::default()
        };
        let in_changed_module_namespace = |name: &mago_word::Word| {
            changed_module_namespaces.contains(&mago_word::empty_word())
                || namespaces_of(name).iter().any(|namespace| changed_module_namespaces.contains(namespace))
        };
        // A hook reads a whole file's analysis, so with one each file runs whole.
        let hooked = self
            .plugin_registry
            .has_external_after_file_analysis_hooks()
            .map_err(mago_analyzer::error::AnalysisError::from)?
            || self
                .plugin_registry
                .has_external_after_analysis_hooks()
                .map_err(mago_analyzer::error::AnalysisError::from)?;
        let mut asked: HashMap<FileId, AskedMethods> = HashMap::default();
        for file_id in &unchanged_file_ids {
            let Ok(file) = self.database.get(file_id) else {
                continue;
            };
            let name = mago_word::word(file.name.as_ref());
            let reads_apart = self.file_states.get(file_id).is_some_and(|state| {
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
                    || migrations_changed && !state.entry_keys.modules.is_empty()
                    || !changed_bindings.is_empty()
                        && (!state.entry_keys.modules.is_empty()
                            || state.reads.bindings.iter().any(|name| changed_bindings.contains(name)))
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
            });
            // A kept error that names a place in a module that moved names it where the module stood.
            let names_a_moved_place = !moved_modules.is_empty()
                && self.file_states.get(file_id).is_some_and(|state| {
                    [&state.analysis_issues, &state.unreconciled_analysis_issues, &state.codebase_issues]
                        .into_iter()
                        .flat_map(|issues| issues.iter())
                        .flat_map(|issue| &issue.annotations)
                        .any(|annotation| moved_modules.contains(&annotation.span.file_id))
                });
            if reads_apart || reads_changed(name, file_id) || reported_on.contains(file_id) || names_a_moved_place {
                invalid_files.insert(name);
            }
            if !reads_apart
                && !hooked
                && !file.contents().windows(6).any(|bytes| bytes == b"@mago-")
                && let Some(methods) = asked_methods(
                    *file_id,
                    name,
                    &merged_codebase,
                    &changed_symbols,
                    &invalid_symbols,
                    &readers_of_changed,
                    &previous_native_symbol_references,
                )
            {
                asked.insert(*file_id, methods);
            }
        }
        let files_to_skip = self.files_to_skip(&unchanged_file_ids, &invalid_files);
        // A file the change does not reach keeps every answer it holds.
        asked.retain(|file_id, _| !files_to_skip.contains(file_id));
        self.count(|work| {
            work.asked_methods = asked.values().flat_map(|methods| methods.asked.iter().copied()).collect();
        });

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
        // The analyzer passes over a safe method, whose answers stay the ones the file holds.
        for key in asked.values().flat_map(|methods| methods.passed_over.iter().copied()) {
            merged_codebase.safe_symbol_members.insert(key);
        }
        let mut settings = self.settings.clone();
        settings.diff |= !asked.is_empty();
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
            before_issues,
            per_file_effect_summaries,
            per_file_package_errors,
            lowering_inputs,
        } = self.run_analyzer_selective(
            &mut merged_codebase,
            symbol_references,
            &settings,
            &files_to_skip,
            &asked.values().flat_map(|methods| methods.passed_over.iter().copied()).collect::<Vec<_>>(),
            self.keeps_lowering_inputs,
        )?;
        let mut per_file_call_targets = per_file_call_targets;
        let mut per_file_effect_summaries = per_file_effect_summaries;
        let mut lowering_inputs = lowering_inputs;
        for (file_id, methods) in &asked {
            let Some(state) = self.file_states.get(file_id) else {
                continue;
            };
            let passed_over: Vec<_> = methods
                .passed_over
                .iter()
                .filter_map(|(class, method)| {
                    Some(merged_codebase.get_method_by_id(&MethodIdentifier::new(*class, *method))?.span)
                })
                .collect();
            let held =
                |start: u32| passed_over.iter().any(|span| start >= span.start.offset && start < span.end.offset);
            if let Some(issues) = per_file_issues.get_mut(file_id) {
                let in_held = |issue: &Issue| issue.primary_span().is_some_and(|span| held(span.start.offset));
                *issues = state
                    .unreconciled_analysis_issues
                    .iter()
                    .filter(|issue| in_held(issue))
                    .chain(issues.iter().filter(|issue| !in_held(issue)))
                    .cloned()
                    .collect();
            }
            // What the lowering would take from this run covers the asked methods alone, so the file keeps none.
            let targets = match lowering_inputs.remove(file_id) {
                Some((input, _)) => Some(compact(input.into_call_targets())),
                None => per_file_call_targets.remove(file_id),
            };
            if let Some(targets) = targets {
                let mut merged: Vec<_> = state
                    .call_targets
                    .iter()
                    .filter(|((start, _), _)| held(*start))
                    .chain(targets.iter().filter(|((start, _), _)| !held(*start)))
                    .cloned()
                    .collect();
                merged.sort_by_key(|(range, _)| *range);
                per_file_call_targets.insert(*file_id, merged.into_boxed_slice());
            }
            if let Some(summaries) = per_file_effect_summaries.get_mut(file_id) {
                let store = self.queries.lock().unwrap_or_else(PoisonError::into_inner);
                let mut merged = state.effect_summaries.read(store.as_ref().map(|store| &store.objects)).to_vec();
                for summary in summaries.drain(..) {
                    match merged.iter_mut().find(|held| held.body() == summary.body()) {
                        Some(held) => *held = summary,
                        None => merged.push(summary),
                    }
                }
                *summaries = merged;
            }
            let reads = reads_by_file.entry(*file_id).or_default();
            for (listing, answer) in &state.reads.listings {
                reads.listings.entry(*listing).or_insert(*answer);
            }
            reads.bindings.extend(&state.reads.bindings);
        }
        self.analyzed_files = per_file_issues.keys().copied().collect();
        self.last_change =
            Some(PassChange { deleted, diff: changed, modules: changed_modules, bindings: pass_bindings });
        #[cfg(not(target_arch = "wasm32"))]
        self.forget_checked_laws();
        self.take_pass_reads(pass_reads, files_to_skip.is_empty());
        self.class_logs.extend(class_logs);
        self.external_symbol_references =
            kept_when_equal(std::mem::take(&mut self.external_symbol_references), external_symbol_references);
        self.late_symbol_references =
            kept_when_equal(std::mem::take(&mut self.late_symbol_references), late_symbol_references);
        self.native_symbol_references = kept_when_equal(previous_native_symbol_references, native_symbol_references);
        self.lifecycle_issues = after_round(
            std::mem::take(&mut self.lifecycle_issues),
            std::mem::take(&mut analysis_result.issues),
            &snapshots,
        );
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
        if let Some(before_issues) = before_issues {
            self.before_issues = before_issues;
        }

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
                    declarations: merged_codebase.get_file_signature(&file_id).map(FileDeclarations::of),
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
        self.store_lowering_inputs(lowering_inputs);

        self.take_codebase(merged_codebase);
        self.refresh_late_reference_issues();

        Ok(Pass::Analyzed(analysis_result))
    }

    /// The class-likes that win over a default one, spec section 23: the ones the project's files declare, `declared`,
    /// each by its name as written and whether it is PHP#, and the standard library's, from its codex.
    fn namespace_classes_of(&self, declared: impl IntoIterator<Item = (Word, bool)>) -> NamespaceClasses {
        let library = self.library.iter().flat_map(|library| library.declared());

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
        let mut codebase = CodebaseMetadata::clone(&self.codebase);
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
        self.refused_in_sharp(issues)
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
            .chain(
                self.native_symbol_references
                    .member_reads_of(symbols)
                    .map(|(reader, _)| ReferenceOrigin::Symbol(reader)),
            )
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
        passed_over: &[SymbolIdentifier],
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
        let after_file = plugin_registry
            .has_external_after_file_analysis_hooks()
            .map_err(mago_analyzer::error::AnalysisError::from)?;
        let after_analysis =
            plugin_registry.has_external_after_analysis_hooks().map_err(mago_analyzer::error::AnalysisError::from)?;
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
        // A host reports only on the files under the configuration's `paths`, never on a `.sharp` file under `includes`,
        // which only the checker's own errors refuse.
        let in_project = |issue: &Issue| {
            issue.primary_span().is_none_or(|span| {
                !self.included_files.contains(&span.file_id)
                    && self.database.get_ref(&span.file_id).is_ok_and(|file| file.file_type == FileType::Host)
            })
        };
        let references_changed = before.references != *self.external_symbol_references;
        let external_symbol_references = before.references;
        // A class asked in part is judged on all its uses, so the check reads the kept ones of its skipped methods too.
        let mut additional_symbol_references = external_symbol_references.clone();
        additional_symbol_references.extend(current_symbol_references.made_by(passed_over));
        let effective_skip_files = if references_changed { HashSet::default() } else { skip_files.clone() };
        if external_session.is_some() {
            let project_files = self
                .database
                .files()
                .filter(|file| file.file_type == FileType::Host && !self.included_files.contains(&file.id));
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
        // The project's plain PHP outside its sources is read the same way, for its uses alone, spec section 5.
        let caller_files: HashSet<FileId> = self
            .database
            .files()
            .filter(|file| settings.plain_uses && is_plain_caller(file))
            .map(|file| file.id)
            .collect();
        let summarized_files: HashSet<FileId> = self
            .database
            .files()
            .filter(|file| file.file_type == FileType::Vendored && Dialect::of(file).is_sharp())
            .map(|file| file.id)
            .chain(caller_files.iter().copied())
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
        let analyzing_bar = (self.use_progress_bars && !host_files.is_empty())
            .then(|| create_progress_bar(host_files.len(), "🔬 Analyzing", ProgressBarTheme::Green));
        #[cfg(not(target_arch = "wasm32"))]
        let hang_watcher = trace_enabled.then(|| HangWatcher::spawn(threads::most()));
        #[cfg(not(target_arch = "wasm32"))]
        let slowest_files = trace_enabled.then(SlowestFiles::new);

        let results = threads::spread(host_files.len(), || {
            host_files
                .into_par_iter()
                .map_init(LocalArena::new, |arena, source_file| {
                    #[cfg(not(target_arch = "wasm32"))]
                    let _hang_guard = hang_watcher.as_ref().map(|watcher| watcher.track(Arc::clone(&source_file)));
                    #[cfg(not(target_arch = "wasm32"))]
                    let file_start = trace_enabled.then(Instant::now);
                    let file_id = source_file.id;
                    let mut analysis_result = AnalysisResult::new(SymbolReferences::new());

                    let program = parse_file_with_settings(arena, &source_file, parser_settings);
                    let parse_issues: IssueCollection = program.errors.iter().map(Issue::from).collect();
                    let resolved_names = NameResolver::new(arena).resolve_in(
                        program,
                        namespace_classes,
                        changing_members,
                        extern_namespaces,
                    );

                    let semantics_checker = SemanticsChecker::new(settings.version);
                    let mut analyzer = Analyzer::new(
                        arena,
                        &source_file,
                        &resolved_names,
                        codebase,
                        plugin_registry,
                        settings.clone(),
                    );
                    let hosted = !self.included_files.contains(&file_id);
                    if hosted && let Some(requirements) = node_analysis_requirements.as_ref() {
                        analyzer = analyzer.with_node_analysis_requirements(requirements);
                    }
                    if let Some(session) = external_session.as_deref() {
                        analyzer = analyzer.with_external_analysis_session(session);
                    }
                    if !additional_symbol_references.is_empty() {
                        analyzer = analyzer.with_additional_symbol_references(&additional_symbol_references);
                    }
                    if caller_files.contains(&file_id) {
                        let mut artifacts = analyzer.analyze_with_artifacts(program, &mut analysis_result)?;
                        let mut uses = AnalysisResult::new(std::mem::take(&mut analysis_result.symbol_references));
                        uses.issues = IssueCollection::default();
                        arena.reset();
                        if let Some(analyzing_bar) = &analyzing_bar {
                            analyzing_bar.inc(1);
                        }

                        return Ok((
                            file_id,
                            uses,
                            IssueCollection::default(),
                            None,
                            std::mem::take(&mut artifacts.effect_summaries),
                            HashSet::default(),
                            BTreeSet::new(),
                            None,
                            None,
                        ));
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
                            BTreeSet::new(),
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
                    let snapshot = if hosted && (after_file || after_analysis) {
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
                    let asked_bindings: BTreeSet<mago_word::Word> =
                        std::mem::take(&mut artifacts.asked_bindings).into_iter().collect();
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
                        asked_bindings,
                        lowering_input,
                        call_targets,
                    ))
                })
                .collect::<Result<Vec<_>, OrchestratorError>>()
        })?;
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
        let before_issues: Option<IssueCollection> =
            external_session.is_some().then(|| before.issues.into_iter().filter(in_project).collect());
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
        for (
            file_id,
            result,
            parse_issues,
            snapshot,
            effect_summaries,
            listings,
            asked_bindings,
            lowering_input,
            call_targets,
        ) in results
        {
            per_file_effect_summaries.insert(file_id, effect_summaries);
            if caller_files.contains(&file_id) {
                aggregated_result.symbol_references.extend(result.symbol_references);
                continue;
            }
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
            if !asked_bindings.is_empty() {
                reads_by_file.entry(file_id).or_default().bindings = asked_bindings;
            }
            if !listings.is_empty() {
                let session = external_session
                    .as_deref()
                    .unwrap_or_else(|| listing_session.get_or_init(|| self.external_session()));
                let listings =
                    listings.into_iter().map(|listing| (listing, listing.answer(codebase, session))).collect();
                reads_by_file.entry(file_id).or_default().listings = listings;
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
        // Only an extension host's hooks make any, so most files have none to copy.
        for file_id in &effective_skip_files {
            if let Some(state) = self.file_states.get(file_id)
                && !state.late_symbol_references.is_empty()
            {
                late_symbol_references.extend(state.late_symbol_references.clone());
            }
        }
        for references in late_symbol_references_by_file.values() {
            late_symbol_references.extend(references.clone());
        }

        let mut native_symbol_references = std::mem::take(&mut aggregated_result.symbol_references);
        let references =
            SymbolReferenceParts::new(&native_symbol_references, &external_symbol_references, &late_symbol_references);

        let codebase_issues = codebase.take_issues(true);

        if after_analysis {
            let mut project_files = snapshots.clone();
            project_files.sort_unstable_by_key(|snapshot| snapshot.file_id());

            let late_reconciler = (!late_symbol_references.is_empty())
                .then(|| LateSymbolReferenceIssueReconciler::new(codebase, references));
            let mut project_result = AnalysisResult::new(std::mem::take(&mut native_symbol_references));
            project_result.issues.extend(before_issues.iter().flatten().cloned());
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

        let reduced = plugin_registry
            .run_external_worker_reducers(external_session.as_deref())
            .map_err(mago_analyzer::error::AnalysisError::from)?;
        aggregated_result.issues.extend(reduced.into_iter().filter(in_project));

        if !after_analysis {
            snapshots.clear();
        }

        // The safe marks tell this pass which code its skipped files' cached results stand for. An analysis of one file
        // after it, as the compile step runs, analyzes and types the whole file.
        codebase.safe_symbols.clear();
        codebase.safe_symbol_members.clear();

        let SessionReads { files, project_hooks: pass_reads, class_logs } =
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
            before_issues,
            per_file_effect_summaries,
            per_file_package_errors,
            lowering_inputs,
        })
    }
}

/// The lifecycle issues after a round of an analysis kept between edits: `earlier`, those of the rounds before, less
/// each on a file of `snapshots`, which this round handed the after-analysis hooks and so reports again, and those
/// `round` repeats, with `round`'s own. An issue in no file stays until the next full analysis replaces them all.
fn after_round(
    earlier: IssueCollection,
    round: IssueCollection,
    snapshots: &[Arc<FileAnalysisSnapshot>],
) -> IssueCollection {
    let handed = snapshots.iter().map(|snapshot| snapshot.file_id()).collect::<HashSet<_>>();
    let mut issues: IssueCollection = earlier
        .into_iter()
        .filter(|issue| {
            !issue.primary_span().is_some_and(|span| handed.contains(&span.file_id))
                && !round.iter().any(|new| new == issue)
        })
        .collect();
    issues.extend(round);

    issues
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
    plain_uses: bool,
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
    if plain_uses && is_plain_caller(file) {
        metadata.read_for_uses(file.id);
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
        // A name no class has is a constant's, so most edits don't wait for the constants, which are PHP's nearly all.
        match codebase.get_class_like(name) {
            Some(class_like) => class_like.flags.is_built_in(),
            None => codebase.get_constant(name).is_some_and(|constant| constant.flags.is_built_in()),
        }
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
