use std::borrow::Cow;
use std::collections::VecDeque;
use std::collections::hash_map::Entry;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_word::StableMap;
use mago_word::StableSet;
use smallvec::SmallVec;

use mago_database::file::DevPackage;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::file::FolderNamespace;
use mago_names::EXPORT;
use mago_names::IMPORT;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_span::Span;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;
use mago_word::ascii_lowercase_constant_name_word;
use mago_word::ascii_lowercase_word;
use mago_word::concat_word;
use mago_word::empty_word;
use mago_word::word;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::ParallelIterator;

use crate::DEFAULTS_TRAIT_SUFFIX;
use crate::assertion::Assertion;
use crate::defaults_trait_name;
use crate::diff::CodebaseDiff;
use crate::graph::strongly_connected_parts;
use crate::identifier::method::MethodIdentifier;
use crate::issue::ScanningIssueKind;
use crate::metadata::attribute::AttributeMetadata;
use crate::metadata::attribute::ConstantExpression;
use crate::metadata::class_like::ClassLikeMetadata;
use crate::metadata::class_like::ParsedField;

use crate::metadata::class_like_constant::ClassLikeConstantMetadata;
use crate::metadata::constant::ConstantMetadata;
use crate::metadata::enum_case::EnumCaseMetadata;
use crate::metadata::r#extern::ExternMetadata;
use crate::metadata::r#extern::ExternNamespaceMetadata;
use crate::metadata::flags::MetadataFlags;
use crate::metadata::function_like::FunctionLikeMetadata;
use crate::metadata::module::ModuleMetadata;
use crate::metadata::module::NamespaceImportMetadata;
use crate::metadata::parameter::FunctionLikeParameterMetadata;
use crate::metadata::property::PropertyMetadata;
use crate::metadata::shared::Shared;
use crate::metadata::ttype::TypeMetadata;
use crate::reference::SymbolReferences;
use crate::signature::FileSignature;
use crate::symbol::SymbolIdentifier;
use crate::symbol::SymbolKind;
use crate::symbol::Symbols;
use crate::ttype::TType;
use crate::ttype::TypeRef;
use crate::ttype::atomic::TAtomic;
use crate::ttype::atomic::object::TObject;
use crate::ttype::template::GenericTemplate;
use crate::ttype::union::TUnion;
use crate::visibility::Visibility;

pub mod attribute;
pub mod class_like;
pub mod class_like_constant;
pub mod constant;
#[cfg(feature = "serde")]
pub mod derived;
pub mod enum_case;
pub mod r#extern;
pub mod flags;
pub mod function_like;
pub mod machine;
pub mod module;
pub mod parameter;
pub mod property;
pub mod property_hook;
pub mod shared;
pub mod ttype;
pub mod version_constraint;

/// Lightweight set of keys extracted from a per-file [`CodebaseMetadata`].
///
/// Used by the incremental engine to efficiently remove a file's contributions from the
/// merged codebase without keeping a full `CodebaseMetadata` clone per file.
/// Created via [`CodebaseMetadata::extract_keys()`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CodebaseEntryKeys {
    /// Class-like FQCN atoms (also used for symbol removal).
    pub class_like_names: Vec<Word>,
    pub class_like_aliases: Vec<(Word, Word, Span)>,
    /// The modules the file declares, as its scan gave them, before population gives each binding its service id.
    pub modules: Vec<ModuleMetadata>,
    /// Function-like `(scope, name)` tuples.
    pub function_like_keys: Vec<(Word, Word)>,
    /// Constant FQN atoms.
    pub constant_names: Vec<Word>,
    /// File IDs that had signatures in this metadata.
    pub file_ids: Vec<FileId>,
}

/// A member a class-like declares, by the name the codex keys it by: a property's with its `$`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Member {
    Method(Word),
    Property(Word),
    Constant(Word),
}

/// What each walk over every class-like reads of one class-like.
///
/// Population makes it from the class-like and the entries its file declares with it each time it writes the
/// class-like, so the walk reads the rows and no class-like.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ClassLikeRow {
    /// The class-like's full name, as [`ClassLikeMetadata::name`] holds it.
    pub name: Word,
    /// The name the class-like is declared by.
    pub original_name: Word,
    pub kind: SymbolKind,
    pub flags: MetadataFlags,
    /// The file that declares the class-like.
    pub file_id: FileId,
    /// Whether the class-like is a variant a family's `parse` can build, as [`ClassLikeMetadata::is_variant_kind`]
    /// answers.
    pub is_variant_kind: bool,
    /// Whether the class-like counts toward its short name, as [`CodebaseMetadata::shares_short_name`] counts.
    pub counts_short_name: bool,
    /// Whether the class-like keys its methods by their exact names, as [`ClassLikeMetadata::exact_names`] says.
    pub exact_names: bool,
    /// Whether the class-like states a law, as [`ClassLikeMetadata::laws`] holds them.
    pub has_laws: bool,
    /// Whether the class-like is a PHP# machine, as [`ClassLikeMetadata::machine`] holds it.
    pub is_machine: bool,
    /// What only a PHP# family, machine, variant or class with initial values has, which most class-likes have none of.
    sharp: Option<Box<SharpRow>>,
}

impl ClassLikeRow {
    /// The key `[Tag("…")]` names, as [`ClassLikeMetadata::tag_key`] reads it.
    #[must_use]
    pub fn tag_key(&self) -> Option<Word> {
        self.sharp.as_ref().and_then(|sharp| sharp.tag_key)
    }

    /// Whether the class-like is a machine that stores as its case's value, as [`CodebaseMetadata::stores_as_value`]
    /// answers.
    #[must_use]
    pub fn stores_as_value(&self) -> bool {
        self.sharp.as_ref().is_some_and(|sharp| sharp.stores_as_value)
    }

    /// The name the class-like goes by as a variant, as [`CodebaseMetadata::variant_name`] gives it.
    #[must_use]
    pub fn variant_name(&self) -> Option<Word> {
        self.sharp.as_ref().and_then(|sharp| sharp.variant_name)
    }

    /// The properties of a PHP# class-like that declare an initial value, by name.
    #[must_use]
    pub fn initial_values(&self) -> &[Word] {
        self.sharp.as_ref().map_or(&[], |sharp| &sharp.initial_values)
    }

    /// The key of each named constructor a PHP# class-like declares.
    #[must_use]
    pub fn named_constructors(&self) -> &[Word] {
        self.sharp.as_ref().map_or(&[], |sharp| &sharp.named_constructors)
    }

    /// Whether the class-like is PHP# and its source writes a method `parse` in it, which is neither the one spec section
    /// 10 gives every class-like nor an extension method.
    #[must_use]
    pub fn writes_parse(&self) -> bool {
        self.sharp.as_ref().is_some_and(|sharp| sharp.writes_parse)
    }

    /// Whether the class-like is a PHP# class, not a struct, that declares the program's entry method, so its file builds
    /// the program.
    #[must_use]
    pub fn declares_program_entry(&self) -> bool {
        self.sharp.as_ref().is_some_and(|sharp| sharp.declares_program_entry)
    }
}

/// The parts of a [`ClassLikeRow`] that most class-likes leave at their defaults, so a row holds them only when one is set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct SharpRow {
    tag_key: Option<Word>,
    stores_as_value: bool,
    variant_name: Option<Word>,
    initial_values: Box<[Word]>,
    declares_program_entry: bool,
    named_constructors: Box<[Word]>,
    writes_parse: bool,
}

/// What a listener of the codebase reads of a method that listens, spec section 21, which population makes each time it
/// writes the method.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ListenerRow {
    /// The name the method is declared by.
    pub original_name: Word,
    /// Where the method is declared.
    pub span: Span,
    /// The event types the method listens to.
    pub listens: Vec<TUnion>,
    /// Whether the method takes a parameter, the event.
    pub takes_event: bool,
}

/// The parents a class-like is a descendant of, as the descendants maps last took it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct ClassLikeParents {
    /// The class and interfaces it names directly, as `direct_classlike_descendants` holds it under them.
    direct: SmallVec<[Word; 2]>,
    /// Every class, interface and trait above it, as `all_class_like_descendants` holds it under them.
    all: Box<[Word]>,
}

/// Holds all analyzed information about the symbols, structures, and relationships within a codebase.
///
/// This acts as the central repository for metadata gathered during static analysis,
/// including details about classes, interfaces, traits, enums, functions, constants,
/// their members, inheritance, dependencies, and associated types.
#[derive(Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
#[allow(clippy::unsafe_derive_deserialize)]
pub struct CodebaseMetadata {
    /// Configuration flag: Should types be inferred based on usage patterns?
    pub infer_types_from_usage: bool,
    /// Map from class-like FQCN (`Word`) to its detailed metadata (`ClassLikeMetadata`), which each copy of the
    /// codebase shares until it changes the entry.
    pub class_likes: WordMap<Shared<ClassLikeMetadata>>,
    /// How many class-likes of the project, its vendors and the standard library have each short name, by the short
    /// name in lowercase. Each population counts the class-likes it wrote again, by their rows.
    #[cfg_attr(feature = "serde", serde(default))]
    short_names: Shared<WordMap<u32>>,
    /// The methods an interop attribute, spec section 23, gives a PHP function name with a string literal, by their
    /// keys in `function_likes`, sorted, under the attribute's name and that PHP name in lowercase, as PHP's function
    /// names ignore case. Each population makes again the rows of the function-likes it wrote.
    #[cfg_attr(feature = "serde", serde(default))]
    interop_names: StableMap<(Word, Word), Vec<(Word, Word)>>,
    /// The methods that carry each attribute, by their keys in `function_likes`, under the attribute's class key. Each
    /// population makes again the rows of the function-likes it wrote.
    #[cfg_attr(feature = "serde", serde(default))]
    methods_by_attribute: WordMap<StableSet<MethodIdentifier>>,
    /// What each walk over every class-like reads of one, by its key, as [`ClassLikeRow`] holds it. Each population
    /// makes again the rows of the class-likes it wrote, so such a walk reads the rows and no class-like.
    #[cfg_attr(feature = "serde", serde(default))]
    class_like_rows: Shared<WordMap<ClassLikeRow>>,
    /// Each method that listens, spec section 21, by its key in `function_likes`, as [`ListenerRow`] holds it. Each
    /// population makes again the rows of the function-likes it wrote.
    #[cfg_attr(feature = "serde", serde(default))]
    listener_rows: Shared<StableMap<(Word, Word), ListenerRow>>,
    /// Each function-like that states a `when`, spec section 7, by its key in `function_likes`. Each population makes
    /// again the keys of the function-likes it wrote, so no population reads the others.
    #[cfg_attr(feature = "serde", serde(default))]
    conditional_function_likes: StableSet<(Word, Word)>,
    /// The parents each class-like is a descendant of in `all_class_like_descendants` and
    /// `direct_classlike_descendants`, by its key, so population moves the class-likes it wrote between the parents they
    /// name, and reads no other class-like.
    #[cfg_attr(feature = "serde", serde(default))]
    class_like_parents: Shared<WordMap<ClassLikeParents>>,
    /// The keys of the class-likes a merge, a removal or a population wrote since the codebase's issues were last
    /// taken, whose rows the next population makes again and whose issues [`Self::take_issues`] takes.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) written_class_likes: WordSet,
    /// The keys of the function-likes a merge, a removal, a population or a body's return wrote since the codebase's
    /// issues were last taken, as `written_class_likes` holds the class-likes'.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) written_function_likes: HashSet<(Word, Word)>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub class_like_aliases: WordMap<Word>,
    #[cfg_attr(feature = "serde", serde(default))]
    class_like_alias_declarations: WordMap<(Word, Span, MetadataFlags)>,
    #[cfg_attr(feature = "serde", serde(skip, default))]
    class_like_aliases_dirty: bool,
    /// Map from a function/method identifier tuple `(scope_id, function_id)` to its metadata (`FunctionLikeMetadata`).
    /// `scope_id` is the FQCN for methods or often `Word::empty()` for global functions. Each copy of the codebase
    /// shares an entry until it changes it.
    pub function_likes: crate::member_reads::FunctionLikes,
    /// Stores the kind (Class, Interface, etc.) for every known symbol FQCN.
    pub symbols: Shared<Symbols>,
    /// Map from global constant FQN (`Word`) to its metadata (`ConstantMetadata`).
    pub constants: Shared<WordMap<Shared<ConstantMetadata>>>,
    /// Map from the target of a PHP# `extern` declaration, keyed as [`ExternMetadata::target`], to every declaration
    /// of it in the order [`ExternMetadata`] sorts them. The first one declares the target, and each later one is a
    /// duplicate.
    #[cfg_attr(feature = "serde", serde(default))]
    pub externs: Shared<StableMap<(Word, Word), Vec<ExternMetadata>>>,
    /// The method or function a PHP# caller sees for each plain PHP method and function whose `extern` line states its
    /// signature, spec section 23: its own, with the line's parameters and return type. Keyed as `function_likes` keys
    /// it, and made again on each population.
    #[cfg_attr(feature = "serde", serde(default))]
    pub extern_signatures: Shared<StableMap<(Word, Word), Shared<FunctionLikeMetadata>>>,
    /// Every PHP# module, spec section 32, in the order [`ModuleMetadata`] sorts them.
    #[cfg_attr(feature = "serde", serde(default))]
    pub modules: Vec<ModuleMetadata>,
    /// Every PHP# `extern namespace`, spec section 23, sorted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub extern_namespaces: Vec<ExternNamespaceMetadata>,
    /// Every name a PHP# file of the project imports from another namespace, spec section 23, sorted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub namespace_imports: Vec<NamespaceImportMetadata>,
    /// Each import of `namespace_imports` that closes a cycle, by its span: the import, then the shortest chain of
    /// imports that leads from the namespace it imports back to its file's. Made again on each population from the
    /// imports alone.
    #[cfg_attr(feature = "serde", serde(default))]
    import_cycles: StableMap<Span, Vec<NamespaceImportMetadata>>,
    /// Map from the lowercase name of a PHP# extension member, spec section 26, to every extension member of that name:
    /// its span and the static method it runs as, in span order.
    #[cfg_attr(feature = "serde", serde(default))]
    pub extensions: WordMap<Vec<(Span, MethodIdentifier)>>,
    /// Map from class/interface FQCN to the set of all its descendants (recursive).
    pub all_class_like_descendants: Shared<WordMap<WordSet>>,
    /// Map from class/interface FQCN to the set of its direct descendants (children).
    pub direct_classlike_descendants: Shared<WordMap<WordSet>>,
    /// Set of symbols (FQCNs) that are considered safe/validated.
    pub safe_symbols: WordSet,
    /// Set of specific members `(SymbolFQCN, MemberName)` that are considered safe/validated.
    pub safe_symbol_members: StableSet<(Word, Word)>,
    /// The class-likes, keyed as `(name, empty)`, and the function-likes whose attributes the `extern` lines of each
    /// file joined, by that file, as [`Self::apply_extern_attributes`] records them, so
    /// [`Self::remove_entries_by_keys`] takes a gone file's attributes from those entries alone.
    #[cfg_attr(feature = "serde", serde(default))]
    extern_attribute_targets: StableMap<FileId, Vec<(Word, Word)>>,
    /// Each `FileSignature` contains a hierarchical tree of `DefSignatureNode` representing
    /// top-level symbols (classes, functions, constants) and their nested members (methods, properties).
    pub file_signatures: Shared<StableMap<FileId, Shared<FileSignature>>>,
    /// Per-patch class-like metadata, keyed by FQCN.
    ///
    /// Vendor and patch files declare symbols under the same FQCN, so patches cannot share
    /// the `class_likes` map. At most one patch may target a given symbol; a second patch for
    /// the same FQCN is diagnosed as a [`PatchDuplicateTarget`](ScanningIssueKind::PatchDuplicateTarget)
    /// rather than silently overwriting the first. Entries here are folded into `class_likes`
    /// by [`apply_patches_pass`](Self::apply_patches_pass).
    pub patch_class_likes: WordMap<ClassLikeMetadata>,
    /// Per-patch function-like metadata, keyed by `(scope, name)`.
    ///
    /// The key matches the existing `function_likes` key shape: the FQCN for methods,
    /// `empty_word()` for free functions.
    pub patch_function_likes: StableMap<(Word, Word), FunctionLikeMetadata>,
    /// Per-patch constant metadata, keyed by FQN.
    pub patch_constants: WordMap<ConstantMetadata>,
    /// The name of each host or vendored file the scan read, its path from the workspace, or its absolute path for a
    /// file outside the workspace, keyed by the file. Of two declarations of one name, the one whose file's name sorts
    /// first keeps it, and the duplicate's error names that file.
    #[cfg_attr(feature = "serde", serde(default))]
    file_names: StableMap<FileId, Word>,
    /// The files of the standard library, the PHP# Composer package, the only code that reaches PHP's root namespace
    /// through `global`, spec section 23.
    #[cfg_attr(feature = "serde", serde(default))]
    standard_library_files: StableSet<FileId>,
    /// The project's plain PHP outside its sources, read for its uses alone: nothing loads a class it declares, so no
    /// class is below another on its account.
    #[cfg_attr(feature = "serde", serde(default))]
    uses_only_files: StableSet<FileId>,
    /// The test files, those of a folder `composer.json` lists under `autoload-dev`, spec section 5: their imports are
    /// no edges of the namespace graph, a module's `imports` line doesn't limit them, and production code can't use a
    /// class one declares, spec sections 23 and 32.
    #[cfg_attr(feature = "serde", serde(default))]
    test_files: StableSet<FileId>,
    /// The application's own files, each of a folder whose nearest `composer.json` does not say `"type": "library"`, test
    /// files included: spec section 5's too-wide and unused-class errors read only the class-likes they declare.
    #[cfg_attr(feature = "serde", serde(default))]
    application_files: StableSet<FileId>,
    /// The dev-only packages each production PHP# file can't use, since a production install leaves them out, by the
    /// file, spec section 5.
    #[cfg_attr(feature = "serde", serde(default))]
    dev_packages: StableMap<FileId, Vec<DevPackage>>,
    /// Each user-defined class-like population filled, as its scan gave it, by its key. Population fills such a
    /// class-like again from it, as a full analysis does, so nothing an earlier fill derived stays. A codebase decoded
    /// to analyze again, as a compile restores the last one, keeps it for that. The prelude holds no user-defined
    /// class-like, so its encoding holds none of it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub(crate) scanned_class_likes: WordMap<Shared<ClassLikeMetadata>>,
}

/// The class-likes, their scans and the function-likes of a codebase, each the copy the codebase holds, as
/// [`CodebaseMetadata::shared_entries`] gives them.
#[derive(Debug)]
#[allow(clippy::struct_field_names)]
pub struct CodebaseEntries {
    class_likes: WordMap<Shared<ClassLikeMetadata>>,
    scanned_class_likes: WordMap<Shared<ClassLikeMetadata>>,
    function_likes: crate::member_reads::FunctionLikes,
}

/// A part of a codebase as [`CodebaseMetadata::into_joined`] takes it apart: what every file's part holds, and the part
/// with the rest when it holds any.
#[derive(Debug)]
pub struct JoinedPart {
    class_likes: WordMap<Shared<ClassLikeMetadata>>,
    scanned_class_likes: WordMap<Shared<ClassLikeMetadata>>,
    function_likes: StableMap<(Word, Word), Shared<FunctionLikeMetadata>>,
    symbols: Symbols,
    file_signatures: StableMap<FileId, Shared<FileSignature>>,
    file_names: StableMap<FileId, Word>,
    standard_library_files: StableSet<FileId>,
    uses_only_files: StableSet<FileId>,
    test_files: StableSet<FileId>,
    application_files: StableSet<FileId>,
    rest: Option<Box<CodebaseMetadata>>,
}

impl CodebaseEntries {
    /// Whether these entries and `other` hold the same class-likes, scans of them and function-likes. Most are the same
    /// copy in both, and only an entry a population wrote again since, which most leave as it was, is compared.
    #[must_use]
    pub fn shares_entries_with(&self, other: &CodebaseEntries) -> bool {
        *self.class_likes == *other.class_likes
            && *self.scanned_class_likes == *other.scanned_class_likes
            && *self.function_likes == *other.function_likes
    }
}

/// The bytes of a part's blob: the table of the distinct words `part` holds, then `part` with each word as its index in
/// that table, so a restore interns each word of a part once, then the bytes of its [`Shared`](shared::Shared) entries,
/// so a restore reads none of them.
///
/// # Errors
///
/// Returns bincode's error when `part` does not encode.
#[cfg(feature = "serde")]
pub fn encode_part(part: &impl serde::Serialize) -> Result<Vec<u8>, bincode::error::EncodeError> {
    let (contents, words) = Word::with_indexes(|| encode_embedded_part(part));
    let mut bytes = bincode::serde::encode_to_vec(&words, bincode::config::standard())?;
    bytes.extend(contents?);

    Ok(bytes)
}

/// The bytes of a part's blob without the table of its words, which the caller installs and stores.
///
/// # Errors
///
/// Returns bincode's error when `part` does not encode.
#[cfg(feature = "serde")]
pub fn encode_embedded_part(part: &impl serde::Serialize) -> Result<Vec<u8>, bincode::error::EncodeError> {
    shared::encode_contents(part)
}

/// The value at the start of a part's blob that [`encode_part`] wrote as `bytes`.
///
/// # Errors
///
/// Returns bincode's error when the table or the value does not decode.
#[cfg(feature = "serde")]
pub fn decode_part<T>(bytes: Vec<u8>) -> Result<T, bincode::error::DecodeError>
where
    T: serde::de::DeserializeOwned,
{
    decode_whole_part(shared::Part::Read(std::sync::Arc::new(bytes)))
}

#[cfg(feature = "serde")]
fn decode_whole_part<T>(part: shared::Part) -> Result<T, bincode::error::DecodeError>
where
    T: serde::de::DeserializeOwned,
{
    let config = bincode::config::standard();
    let (words, read) = bincode::serde::decode_from_slice::<Vec<Word>, _>(part.bytes(), config)?;

    Word::with_table(words, || shared::decode_contents(part, read))
}

/// The value [`encode_embedded_part`] wrote as `contents` with `words` as its table.
///
/// # Errors
///
/// Returns bincode's error when the value does not decode.
#[cfg(feature = "serde")]
pub fn decode_embedded_part<T>(
    words: std::sync::Arc<[Word]>,
    contents: &'static [u8],
) -> Result<T, bincode::error::DecodeError>
where
    T: serde::de::DeserializeOwned,
{
    Word::with_table(words, || shared::decode_contents(shared::Part::Embedded(contents), 0))
}

/// The parts [`CodebaseMetadata::parts`] divides a codebase into by its files' keys.
///
/// One part is for each file and one for the rest, which [`CodebaseMetadata::join`] puts back together. It finds each
/// entry's owner once, so each part costs what it holds.
#[derive(Debug)]
pub struct CodebaseParts<'codebase> {
    codebase: &'codebase CodebaseMetadata,
    owners: Vec<&'codebase CodebaseEntryKeys>,
    /// The first owner whose keys list each class-like name, alias, function-like key and file.
    class_likes: WordMap<usize>,
    aliases: WordMap<usize>,
    function_likes: HashMap<(Word, Word), usize>,
    files: HashMap<FileId, usize>,
    /// What the code of each owner's files declares, by the last owner whose keys list the file, then what the code of
    /// no owner's file declares.
    declared: Vec<Declared<'codebase>>,
}

/// What the code of one owner's files declares, for [`CodebaseParts`], in the order the codebase holds it.
#[derive(Debug, Default)]
struct Declared<'codebase> {
    patch_class_likes: Vec<(Word, &'codebase ClassLikeMetadata)>,
    patch_function_likes: Vec<((Word, Word), &'codebase FunctionLikeMetadata)>,
    patch_constants: Vec<(Word, &'codebase ConstantMetadata)>,
    externs: Vec<((Word, Word), &'codebase ExternMetadata)>,
    modules: Vec<&'codebase ModuleMetadata>,
    extern_namespaces: Vec<&'codebase ExternNamespaceMetadata>,
    namespace_imports: Vec<&'codebase NamespaceImportMetadata>,
    extensions: Vec<(Word, &'codebase (Span, MethodIdentifier))>,
}

impl CodebaseParts<'_> {
    /// The part of the codebase the file at `index` of the owners owns, as [`CodebaseMetadata::remove_entries_by_keys`]
    /// removes a file's entries but for its constants: its class-likes, their scans and symbols, aliases and
    /// function-likes, and its file's own records, each unless the keys of a file before it name them, and what its file's code declares,
    /// unless a file after it lists that file too. At the owners' count, the rest of the codebase: what no file owns,
    /// with every constant, since PHP's own are most of them and dividing them reads each, and the records no file
    /// divides. Each entry is the copy the codebase holds.
    #[must_use]
    pub fn part(&self, index: usize) -> CodebaseMetadata {
        let Some(keys) = self.owners.get(index) else {
            return self.rest();
        };
        let codebase = self.codebase;
        let first = |owner: Option<&usize>| owner == Some(&index);
        let class_names: Vec<Word> =
            keys.class_like_names.iter().copied().filter(|name| first(self.class_likes.get(name))).collect();
        let mut part = CodebaseMetadata {
            symbols: Shared::new(codebase.symbols.part(&class_names)),
            ..CodebaseMetadata::default()
        };
        for name in &class_names {
            if let Some(class_like) = codebase.class_likes.get(name) {
                part.class_likes.insert(*name, Shared::clone(class_like));
            }
            if let Some(class_like) = codebase.scanned_class_likes.get(name) {
                part.scanned_class_likes.insert(*name, Shared::clone(class_like));
            }
        }
        for (alias, _, _) in keys.class_like_aliases.iter().filter(|(alias, _, _)| first(self.aliases.get(alias))) {
            if let Some(declaration) = codebase.class_like_alias_declarations.get(alias) {
                part.class_like_alias_declarations.insert(*alias, *declaration);
            }
        }
        for key in keys.function_like_keys.iter().filter(|key| first(self.function_likes.get(*key))) {
            if let Some(function_like) = codebase.function_likes.get(key) {
                part.function_likes.insert(*key, Shared::clone(function_like));
            }
        }
        for file in keys.file_ids.iter().filter(|file| first(self.files.get(*file))) {
            if let Some(signature) = codebase.file_signatures.get(file) {
                part.file_signatures.insert(*file, signature.clone());
            }
            if let Some(name) = codebase.file_names.get(file) {
                part.file_names.insert(*file, *name);
            }
            if codebase.standard_library_files.contains(file) {
                part.standard_library_files.insert(*file);
            }
            if codebase.uses_only_files.contains(file) {
                part.uses_only_files.insert(*file);
            }
            if codebase.test_files.contains(file) {
                part.test_files.insert(*file);
            }
            if codebase.application_files.contains(file) {
                part.application_files.insert(*file);
            }
            if let Some(packages) = codebase.dev_packages.get(file) {
                part.dev_packages.insert(*file, packages.clone());
            }
        }
        self.declared[index].fill(&mut part);

        part
    }

    /// What the codebase holds that no owner owns: each entry whose name, alias, key or file no owner's keys hold, each
    /// item whose span's file no owner's keys list, the symbols of no owner's class-likes, and every record no file
    /// divides.
    fn rest(&self) -> CodebaseMetadata {
        let CodebaseMetadata {
            infer_types_from_usage,
            class_likes,
            short_names,
            interop_names,
            methods_by_attribute,
            class_like_rows,
            listener_rows,
            class_like_parents,
            written_class_likes: _,
            written_function_likes: _,
            class_like_aliases,
            class_like_alias_declarations,
            class_like_aliases_dirty: _,
            function_likes,
            symbols,
            constants,
            externs,
            extern_signatures,
            modules: _,
            extern_namespaces: _,
            namespace_imports: _,
            import_cycles,
            extensions: _,
            conditional_function_likes,
            all_class_like_descendants,
            direct_classlike_descendants,
            safe_symbols,
            safe_symbol_members,
            extern_attribute_targets,
            file_signatures,
            patch_class_likes: _,
            patch_function_likes: _,
            patch_constants: _,
            file_names,
            standard_library_files,
            uses_only_files,
            test_files,
            application_files,
            dev_packages,
            scanned_class_likes,
        } = self.codebase;
        let unowned = |file: &FileId| !self.files.contains_key(file);
        let mut rest = CodebaseMetadata {
            infer_types_from_usage: *infer_types_from_usage,
            short_names: short_names.clone(),
            interop_names: interop_names.clone(),
            methods_by_attribute: methods_by_attribute.clone(),
            class_like_rows: class_like_rows.clone(),
            listener_rows: listener_rows.clone(),
            conditional_function_likes: conditional_function_likes.clone(),
            class_like_parents: class_like_parents.clone(),
            import_cycles: import_cycles.clone(),
            class_like_aliases: class_like_aliases.clone(),
            symbols: symbols.clone(),
            constants: constants.clone(),
            extern_signatures: extern_signatures.clone(),
            all_class_like_descendants: all_class_like_descendants.clone(),
            direct_classlike_descendants: direct_classlike_descendants.clone(),
            safe_symbols: safe_symbols.clone(),
            safe_symbol_members: safe_symbol_members.clone(),
            extern_attribute_targets: extern_attribute_targets.clone(),
            standard_library_files: standard_library_files.iter().copied().filter(unowned).collect(),
            uses_only_files: uses_only_files.iter().copied().filter(unowned).collect(),
            test_files: test_files.iter().copied().filter(unowned).collect(),
            application_files: application_files.iter().copied().filter(unowned).collect(),
            ..CodebaseMetadata::default()
        };
        for name in self.class_likes.keys() {
            rest.symbols.remove(*name);
        }
        for (name, class_like) in class_likes.iter().filter(|(name, _)| !self.class_likes.contains_key(*name)) {
            rest.class_likes.insert(*name, Shared::clone(class_like));
        }
        for (name, class_like) in scanned_class_likes.iter().filter(|(name, _)| !self.class_likes.contains_key(*name)) {
            rest.scanned_class_likes.insert(*name, Shared::clone(class_like));
        }
        for (key, function_like) in function_likes.iter().filter(|(key, _)| !self.function_likes.contains_key(*key)) {
            rest.function_likes.insert(*key, Shared::clone(function_like));
        }
        for (alias, declaration) in
            class_like_alias_declarations.iter().filter(|(alias, _)| !self.aliases.contains_key(*alias))
        {
            rest.class_like_alias_declarations.insert(*alias, *declaration);
        }
        for (file, signature) in file_signatures.iter().filter(|(file, _)| unowned(file)) {
            rest.file_signatures.insert(*file, signature.clone());
        }
        for (file, name) in file_names.iter().filter(|(file, _)| unowned(file)) {
            rest.file_names.insert(*file, *name);
        }
        for (file, packages) in dev_packages.iter().filter(|(file, _)| unowned(file)) {
            rest.dev_packages.insert(*file, packages.clone());
        }
        let (unowned, owned) = (&self.declared[self.owners.len()], &self.declared[..self.owners.len()]);
        unowned.fill(&mut rest);
        // Where no file declares an `extern`, the rest holds the codebase's own map.
        if owned.iter().all(|declared| declared.externs.is_empty()) {
            rest.externs = Shared::clone(externs);
        }

        rest
    }
}

impl Declared<'_> {
    /// Puts what this owner's files declare into `part`.
    fn fill(&self, part: &mut CodebaseMetadata) {
        for (name, patch) in &self.patch_class_likes {
            part.patch_class_likes.insert(*name, (*patch).clone());
        }
        for (key, patch) in &self.patch_function_likes {
            part.patch_function_likes.insert(*key, (*patch).clone());
        }
        for (name, patch) in &self.patch_constants {
            part.patch_constants.insert(*name, (*patch).clone());
        }
        for (target, declaration) in &self.externs {
            part.externs.entry(*target).or_default().push((*declaration).clone());
        }
        part.modules = self.modules.iter().map(|module| (*module).clone()).collect();
        part.extern_namespaces = self.extern_namespaces.iter().map(|declaration| **declaration).collect();
        part.namespace_imports = self.namespace_imports.iter().map(|import| **import).collect();
        for (name, member) in &self.extensions {
            part.extensions.entry(*name).or_default().push(**member);
        }
    }
}

impl CodebaseMetadata {
    /// Creates a new, empty `CodebaseMetadata` with default values.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn add_class_like_alias(&mut self, alias: Word, target: Word, span: Span, flags: MetadataFlags) {
        let replace =
            self.class_like_alias_declarations.get(&alias).is_none_or(|(_, existing_span, existing_flags)| {
                should_replace_metadata(
                    &self.file_names,
                    &self.standard_library_files,
                    (*existing_flags, *existing_span),
                    (flags, span),
                )
            });

        if replace {
            self.class_like_alias_declarations.insert(alias, (target, span, flags));
            self.class_like_aliases_dirty = true;
        }
    }

    #[inline]
    pub fn class_like_alias_declarations(&self) -> impl Iterator<Item = (Word, Word, Span)> + '_ {
        self.class_like_alias_declarations.iter().map(|(alias, (target, span, _))| (*alias, *target, *span))
    }

    /// Every class-like a scan of this codebase's files names, each as written: the parents, interfaces, traits,
    /// requirements, inheritors, attributes and alias targets of its class-likes, and each class-like a type its
    /// declarations, docblocks, constants and enum cases give names, which the population resolves.
    #[must_use]
    pub fn named_class_likes(&self) -> WordSet {
        let mut names = WordSet::default();
        let mut unions: Vec<&TUnion> = Vec::new();
        let mut atomics: Vec<&TAtomic> = Vec::new();
        let mut attributes: Vec<&AttributeMetadata> = Vec::new();

        for class_like in self.class_likes.values() {
            names.extend(class_like.direct_parent_class);
            names.extend(&class_like.direct_parent_interfaces);
            names.extend(&class_like.used_traits);
            names.extend(&class_like.require_extends);
            names.extend(&class_like.require_implements);
            names.extend(class_like.permitted_inheritors.iter().flatten());
            names.extend(class_like.imported_type_aliases.values().map(|(class, _, _)| *class));
            attributes.extend(&class_like.attributes);

            for property in class_like.properties.values().chain(class_like.magic_properties.values()) {
                attributes.extend(&property.attributes);
                unions.extend(
                    [
                        &property.type_declaration_metadata,
                        &property.type_metadata,
                        &property.write_type_metadata,
                        &property.default_type_metadata,
                    ]
                    .into_iter()
                    .flatten()
                    .map(|metadata| &metadata.type_union),
                );
                for hook in property.hooks.values() {
                    attributes.extend(&hook.attributes);
                    unions.extend(hook.return_type_metadata.iter().map(|metadata| &metadata.type_union));
                    if let Some(parameter) = &hook.parameter {
                        parameter_types(parameter, &mut unions, &mut attributes);
                    }
                }
            }

            for template in class_like.template_types.values() {
                template_types(template, &mut unions);
            }
            unions.extend(class_like.template_extended_offsets.values().flatten());
            unions.extend(class_like.template_extended_parameters.values().flat_map(|parameters| parameters.values()));
            unions.extend(
                class_like
                    .template_extended_parameter_paths
                    .values()
                    .flatten()
                    .flat_map(|parameters| parameters.values()),
            );
            unions.extend(class_like.type_aliases.values().map(|alias| &alias.type_union));
            unions.extend(class_like.mixins.iter().map(|mixin| &mixin.type_union));

            for constant in class_like.constants.values() {
                attributes.extend(&constant.attributes);
                unions.extend(
                    [&constant.type_declaration, &constant.type_metadata]
                        .into_iter()
                        .flatten()
                        .map(|metadata| &metadata.type_union),
                );
                atomics.extend(&constant.inferred_type);
            }
            for case in class_like.enum_cases.values() {
                attributes.extend(&case.attributes);
                atomics.extend(&case.value_type);
            }
            atomics.extend(&class_like.enum_type);

            for law in class_like.laws.values() {
                function_like_types(law, &mut names, &mut unions, &mut atomics, &mut attributes);
            }
        }

        for function_like in self.function_likes.values() {
            function_like_types(function_like, &mut names, &mut unions, &mut atomics, &mut attributes);
        }

        for constant in self.constants.values() {
            attributes.extend(&constant.attributes);
            unions.extend(constant.type_metadata.iter().map(|metadata| &metadata.type_union));
            unions.extend(&constant.inferred_type);
        }

        names.extend(self.class_like_alias_declarations().map(|(_, target, _)| target));
        names.extend(attributes.into_iter().map(|attribute| attribute.name));
        names.extend(
            unions
                .into_iter()
                .flat_map(TType::get_all_child_nodes)
                .chain(atomics.into_iter().flat_map(|atomic| {
                    let mut nodes = atomic.get_all_child_nodes();
                    nodes.push(TypeRef::Atomic(atomic));
                    nodes
                }))
                .filter_map(TypeRef::named_class_like),
        );

        names
    }

    pub(crate) fn populate_class_like_aliases(&mut self) -> bool {
        if !self.class_like_aliases_dirty {
            return false;
        }

        let previous_aliases = std::mem::take(&mut self.class_like_aliases);
        for alias in previous_aliases.keys().copied() {
            if let Some(metadata) = self.class_likes.get(&alias) {
                self.symbols.add_symbol_name(alias, metadata.kind);
            } else {
                self.symbols.remove(alias);
            }
        }

        let mut aliases = WordMap::default();
        for alias in self.class_like_alias_declarations.keys().copied() {
            if self.class_likes.contains_key(&alias) {
                continue;
            }

            if let Some(actual) = self.resolve_class_like_alias_declaration(alias) {
                aliases.insert(alias, actual);
            }
        }

        let aliases_changed = aliases != previous_aliases;
        self.class_like_aliases = aliases;
        let mut aliases_of: WordMap<Vec<Word>> = WordMap::default();
        for (alias, actual) in &self.class_like_aliases {
            let Some(metadata) = self.class_likes.get(actual) else {
                continue;
            };

            aliases_of.entry(*actual).or_default().push(*alias);
            self.symbols.add_symbol_name(*alias, metadata.kind);
        }

        // Only a class-like an alias names, before or now, holds aliases. Each takes its aliases only when they changed,
        // so a codebase that shares it copies it only then.
        let named: WordSet = previous_aliases.values().chain(self.class_like_aliases.values()).copied().collect();
        for name in named {
            let Some(metadata) = self.class_likes.get_mut(&name) else {
                continue;
            };
            let mut aliases = aliases_of.remove(&name).unwrap_or_default();
            aliases.sort_unstable();
            if metadata.aliases != aliases {
                metadata.aliases = aliases;
            }
        }

        self.class_like_aliases_dirty = false;
        aliases_changed
    }

    /// Makes again the import cycles, from the imports alone, and the rows and maps of each entry written since the
    /// last population, as each population ends by.
    pub fn populate_derived_maps(&mut self) {
        self.populate_import_cycles();
        self.populate_class_like_rows();
        self.populate_function_like_rows();
        self.index_direct_parents();
        self.index_ancestors();
    }

    /// Records each class-like and function-like `part` holds as written, so the next [`Self::populate_derived_maps`]
    /// makes their rows again once `part` joins the codebase in place of the entries it replaces.
    pub fn mark_entries_written(&mut self, part: &CodebaseMetadata) {
        self.written_class_likes.extend(part.class_likes.keys().copied());
        self.written_function_likes.extend(part.function_likes.keys().copied());
    }

    /// Records that `key`'s function-like changed, so the next population makes its rows again and
    /// [`Self::take_issues`] takes its issues.
    pub fn mark_function_like_written(&mut self, key: (Word, Word)) {
        self.written_function_likes.insert(key);
    }

    /// The keys of the function-likes written since the codebase's issues were last taken.
    #[must_use]
    pub fn written_function_likes(&self) -> &HashSet<(Word, Word)> {
        &self.written_function_likes
    }

    pub(crate) fn mark_class_like_written(&mut self, name: Word) {
        self.written_class_likes.insert(name);
    }

    /// The row of each class-like, by its key.
    #[must_use]
    pub fn class_like_rows(&self) -> &WordMap<ClassLikeRow> {
        &self.class_like_rows
    }

    /// The row of the class-like [`Self::get_class_like`] finds by `name`, which decodes none.
    #[must_use]
    pub fn class_like_row(&self, name: Word) -> Option<&ClassLikeRow> {
        let key = self.class_key(name);

        self.class_like_rows
            .get(&key)
            .or_else(|| self.class_like_aliases.get(&key).and_then(|actual| self.class_like_rows.get(actual)))
    }

    /// The row of the class-like `name`, when it was not written since the rows were made, and the codebase holds more of
    /// its file than its uses, so what the codebase keeps of who is above and below it is known too. It decodes no
    /// class-like.
    #[must_use]
    pub fn known_row(&self, name: Word) -> Option<&ClassLikeRow> {
        let key = self.class_key(name);

        self.class_like_rows
            .get(&key)
            .filter(|row| !self.written_class_likes.contains(&key) && !self.uses_only_files.contains(&row.file_id))
    }

    /// Each class, interface and trait above the class-like `name`, when its row is known, which decodes none.
    #[must_use]
    pub fn known_above(&self, name: Word) -> Option<&[Word]> {
        self.known_row(name)?;

        Some(self.class_like_parents.get(&self.class_key(name)).map_or(&[][..], |parents| &*parents.all))
    }

    /// Whether the class-like `name` is known to have no class, interface or trait above it, which decodes none.
    #[must_use]
    pub fn stands_alone(&self, name: Word) -> bool {
        self.known_above(name).is_some_and(<[Word]>::is_empty)
    }

    /// Each class-like whose row `keep` holds, by its key, in the order the codebase holds them, and each written since
    /// the rows were made, whose row is stale or missing, so a walk that `keep` narrows decodes no other class-like.
    pub fn class_likes_where(
        &self,
        keep: impl Fn(&ClassLikeRow) -> bool,
    ) -> impl Iterator<Item = (&Word, &ClassLikeMetadata)> {
        self.class_likes
            .iter()
            .filter(move |(key, _)| {
                self.written_class_likes.contains(*key) || self.class_like_rows.get(*key).is_none_or(&keep)
            })
            .map(|(key, class_like)| (key, &**class_like))
    }

    /// The row of each method that listens, by its key in `function_likes`.
    #[must_use]
    pub fn listener_rows(&self) -> &StableMap<(Word, Word), ListenerRow> {
        &self.listener_rows
    }

    /// Whether any method states a `when`, spec section 7, so the checker follows what each path knows.
    #[must_use]
    pub fn has_conditions(&self) -> bool {
        !self.conditional_function_likes.is_empty()
    }

    /// Makes again the row of each class-like written since the codebase's issues were last taken, and counts its short
    /// name again.
    pub(crate) fn populate_class_like_rows(&mut self) {
        let names: Vec<Word> = self.written_class_likes.iter().copied().collect();
        for name in names {
            let row = self.class_likes.get(&name).map(|class_like| self.make_class_like_row(class_like));
            let counted = self.class_like_rows.get(&name).is_some_and(|row| row.counts_short_name);
            let counts = row.as_ref().is_some_and(|row| row.counts_short_name);
            if counted != counts {
                let key = short_name_key(name.as_bytes());
                if counts {
                    *self.short_names.entry(key).or_insert(0) += 1;
                } else if let Some(count) = self.short_names.get_mut(&key) {
                    *count -= 1;
                    if *count == 0 {
                        self.short_names.remove(&key);
                    }
                }
            }
            match row {
                Some(row) if self.class_like_rows.get(&name) != Some(&row) => {
                    self.class_like_rows.insert(name, row);
                }
                None if self.class_like_rows.contains_key(&name) => {
                    self.class_like_rows.remove(&name);
                }
                _ => {}
            }
        }
    }

    fn make_class_like_row(&self, class_like: &ClassLikeMetadata) -> ClassLikeRow {
        let name = class_like.name.as_bytes();
        let sharp = class_like.flags.is_sharp();
        let key = self.class_key(class_like.name);
        let declared = |method: Word| self.function_likes.get(&(key, method)).filter(|_| sharp);

        let sharp_row = SharpRow {
            tag_key: class_like.tag_key(self).map(word),
            stores_as_value: self.machine_stores_as_value(class_like),
            variant_name: self.variant_name(class_like).map(word),
            initial_values: if sharp {
                class_like
                    .properties
                    .iter()
                    .filter(|(_, property)| property.flags.has_default())
                    .map(|(property, _)| *property)
                    .collect()
            } else {
                Box::default()
            },
            declares_program_entry: sharp
                && class_like.kind.is_class()
                && !class_like.flags.is_struct()
                && class_like.methods.contains(&word(mago_names::PROGRAM_ENTRY)),
            named_constructors: class_like
                .methods
                .iter()
                .filter(|method| declared(**method).is_some_and(|method| method.flags.is_named_constructor()))
                .copied()
                .collect(),
            writes_parse: declared(word("parse"))
                .is_some_and(|parse| parse.span != class_like.span && !parse.flags.is_extension_method()),
        };

        ClassLikeRow {
            name: class_like.name,
            original_name: class_like.original_name,
            kind: class_like.kind,
            flags: class_like.flags,
            file_id: class_like.span.file_id,
            is_variant_kind: class_like.is_variant_kind(),
            counts_short_name: !class_like.flags.is_built_in()
                || (name.len() > 6 && name[..6].eq_ignore_ascii_case(b"Sharp\\")),
            exact_names: class_like.exact_names,
            has_laws: !class_like.laws.is_empty(),
            is_machine: class_like.machine.is_some(),
            sharp: (sharp_row != SharpRow::default()).then(|| Box::new(sharp_row)),
        }
    }

    /// Takes the rows of each function-like written since the codebase's issues were last taken out of the interop
    /// names, the methods by attribute, the listeners and the function-likes with a `when`, then adds the rows of each that is still in the codebase. A
    /// method's first attribute of a mark is the one that names its function.
    pub(crate) fn populate_function_like_rows(&mut self) {
        if self.written_function_likes.is_empty() {
            return;
        }
        let written = &self.written_function_likes;
        for keys in self.interop_names.values_mut() {
            keys.retain(|key| !written.contains(key));
        }
        self.interop_names.retain(|_, keys| !keys.is_empty());
        for methods in self.methods_by_attribute.values_mut() {
            methods.retain(|method| !written.contains(&(method.get_class_name(), method.get_method_name())));
        }
        self.methods_by_attribute.retain(|_, methods| !methods.is_empty());
        if self.listener_rows.keys().any(|key| written.contains(key)) {
            self.listener_rows.retain(|key, _| !written.contains(key));
        }
        self.conditional_function_likes.retain(|key| !written.contains(key));

        let keys: Vec<(Word, Word)> = self.written_function_likes.iter().copied().collect();
        for key in keys {
            let Some(function_like) = self.function_likes.get(&key) else {
                continue;
            };
            if function_like.condition.is_some() {
                self.conditional_function_likes.insert(key);
            }
            if function_like.method_metadata.is_none() {
                continue;
            }
            for attribute in &function_like.attributes {
                self.methods_by_attribute
                    .entry(self.symbols.class_key(attribute.name))
                    .or_default()
                    .insert(MethodIdentifier::new(key.0, key.1));
            }
            for mark in [IMPORT, EXPORT] {
                let Some(attribute) =
                    function_like.attributes.iter().find(|attribute| attribute.name.as_bytes() == mark.as_bytes())
                else {
                    continue;
                };
                if let Some(ConstantExpression::String(name)) =
                    attribute.arguments.first().and_then(|argument| argument.value.as_ref())
                {
                    let keys = self.interop_names.entry((attribute.name, name.to_ascii_lowercase())).or_default();
                    if let Err(at) = keys.binary_search(&key) {
                        keys.insert(at, key);
                    }
                }
            }
            if !function_like.listens.is_empty() {
                let row = ListenerRow {
                    original_name: function_like.original_name,
                    span: function_like.span,
                    listens: function_like.listens.clone(),
                    takes_event: !function_like.parameters.is_empty(),
                };
                self.listener_rows.insert(key, row);
            }
        }
    }

    /// Moves each class-like written since the codebase's issues were last taken between the parents it names directly,
    /// in `direct_classlike_descendants`, as its entry names them now, and gives the class-likes it leaves or joins
    /// below each parent. Each parent whose direct descendants changed, and each written class-like that has direct
    /// descendants, holds them as its `child_class_likes`, as population gives them.
    pub(crate) fn index_direct_parents(&mut self) {
        let names: Vec<Word> = self.written_class_likes.iter().copied().collect();
        let mut changed = WordSet::default();
        for name in names {
            let direct: Vec<Word> = self
                .class_likes
                .get(&name)
                .filter(|class_like| !self.uses_only_files.contains(&class_like.span.file_id))
                .map(|class_like| {
                    class_like.direct_parent_interfaces.iter().chain(&class_like.direct_parent_class).copied().collect()
                })
                .unwrap_or_default();
            let before = self.class_like_parents.get(&name).map(|parents| parents.direct.clone()).unwrap_or_default();
            if before.as_slice() == direct.as_slice() {
                continue;
            }
            for parent in &before {
                if let Some(children) = self.direct_classlike_descendants.get_mut(parent) {
                    children.remove(&name);
                    if children.is_empty() {
                        self.direct_classlike_descendants.remove(parent);
                    }
                }
                changed.insert(*parent);
            }
            for parent in &direct {
                self.direct_classlike_descendants.entry(*parent).or_default().insert(name);
                changed.insert(*parent);
            }
            self.class_like_parents.entry(name).or_default().direct = SmallVec::from_slice(&direct);
        }
        self.give_children(&changed);
    }

    /// Moves each class-like written since the codebase's issues were last taken between the class-likes above it, in
    /// `all_class_like_descendants`, as its entry names them now.
    pub(crate) fn index_ancestors(&mut self) {
        let names: Vec<Word> = self.written_class_likes.iter().copied().collect();
        for name in names {
            let all: Vec<Word> = self
                .class_likes
                .get(&name)
                .filter(|class_like| !self.uses_only_files.contains(&class_like.span.file_id))
                .map(|class_like| {
                    class_like
                        .all_parent_interfaces
                        .iter()
                        .chain(&class_like.all_parent_classes)
                        .chain(&class_like.used_traits)
                        .copied()
                        .collect()
                })
                .unwrap_or_default();
            let before = self.class_like_parents.get(&name).map(|parents| parents.all.clone()).unwrap_or_default();
            if *before == *all {
                continue;
            }
            for parent in &before {
                if let Some(descendants) = self.all_class_like_descendants.get_mut(parent) {
                    descendants.remove(&name);
                    if descendants.is_empty() {
                        self.all_class_like_descendants.remove(parent);
                    }
                }
            }
            for parent in &all {
                self.all_class_like_descendants.entry(*parent).or_default().insert(name);
            }
            self.class_like_parents.entry(name).or_default().all = all.into_boxed_slice();
        }
        let gone: Vec<Word> =
            self.written_class_likes.iter().copied().filter(|name| !self.class_likes.contains_key(name)).collect();
        for name in gone {
            self.class_like_parents.remove(&name);
        }
    }

    /// Gives each class-like of `changed`, and each written one, the direct descendants `direct_classlike_descendants`
    /// holds for it as its `child_class_likes`, when it holds others. A class-like left without any keeps the ones it
    /// held, as a population of the whole codebase leaves it.
    fn give_children(&mut self, changed: &WordSet) {
        let parents: Vec<Word> = changed.iter().chain(self.written_class_likes.iter()).copied().collect();
        for parent in parents {
            let Some(children) = self.direct_classlike_descendants.get(&parent) else {
                continue;
            };
            if let Some(metadata) = self.class_likes.get_mut(&parent)
                && metadata.child_class_likes.as_ref() != Some(children)
            {
                metadata.child_class_likes = Some(children.clone());
            }
        }
    }

    /// Finds each import that closes a cycle of imports between namespaces, spec section 23. The namespaces of one
    /// strongly connected part of the import graph lead to each other, so an import closes a cycle when the namespace
    /// it imports is another one of its own namespace's part, and one walk breadth first from that namespace, over the
    /// imports in their order, finds the shortest chain back to every namespace of the part.
    pub(crate) fn populate_import_cycles(&mut self) {
        let mut nodes = WordMap::default();
        let mut node = |namespace: &[u8]| {
            let next = nodes.len();
            *nodes.entry(ascii_lowercase_word(namespace)).or_insert(next)
        };
        let edges: Vec<(usize, usize)> = self
            .namespace_imports
            .iter()
            .map(|import| (node(import.namespace.as_bytes()), node(self.imported_namespace(import.name.as_bytes()))))
            .collect();
        let mut outgoing = vec![Vec::new(); nodes.len()];
        for (import, &(from, _)) in edges.iter().enumerate() {
            outgoing[from].push(import);
        }
        let successors: Vec<Vec<usize>> =
            outgoing.iter().map(|imports| imports.iter().map(|&import| edges[import].1).collect()).collect();
        let mut parts = vec![0; nodes.len()];
        for (part, members) in strongly_connected_parts(&successors).into_iter().enumerate() {
            for member in members {
                parts[member] = part;
            }
        }

        let mut walks: HashMap<usize, Vec<Option<usize>>> = HashMap::default();
        let mut cycles = StableMap::default();
        for (own, &(from, start)) in edges.iter().enumerate() {
            if from == start || parts[from] != parts[start] {
                continue;
            }

            let reached_by = walks.entry(start).or_insert_with(|| {
                let mut reached_by = vec![None; outgoing.len()];
                let mut pending = VecDeque::from([start]);
                while let Some(namespace) = pending.pop_front() {
                    for &import in &outgoing[namespace] {
                        let next = edges[import].1;
                        if next != start && reached_by[next].is_none() {
                            reached_by[next] = Some(import);
                            pending.push_back(next);
                        }
                    }
                }

                reached_by
            });
            let mut chain = Vec::new();
            let mut at = from;
            while at != start
                && let Some(import) = reached_by[at]
            {
                chain.push(self.namespace_imports[import]);
                at = edges[import].0;
            }
            chain.push(self.namespace_imports[own]);
            chain.reverse();
            cycles.insert(self.namespace_imports[own].span, chain);
        }

        self.import_cycles = cycles;
    }

    /// The namespace an import of `name` reaches: the namespace of the class-like, function or constant it names, or
    /// the namespace it names itself.
    fn imported_namespace<'name>(&self, name: &'name [u8]) -> &'name [u8] {
        let parent = name.iter().rposition(|byte| *byte == b'\\').map_or(&name[..0], |separator| &name[..separator]);
        let named = word(name);
        if !self.class_like_exists(named) && self.namespace_exists(named) { name } else { parent }
    }

    /// The class-like `alias` names in the end, by its key: a `class_alias()` declaration names its target as written,
    /// which [`Self::class_key`] keys, exact for a PHP# class-like, spec section 24, and lowercase for an alias.
    fn resolve_class_like_alias_declaration(&self, alias: Word) -> Option<Word> {
        let mut current = self.class_key(self.class_like_alias_declarations.get(&alias)?.0);

        for _ in 0..self.class_like_alias_declarations.len() {
            if self.class_likes.contains_key(&current) {
                return Some(current);
            }

            current = self.class_key(self.class_like_alias_declarations.get(&current)?.0);
        }

        None
    }

    #[inline]
    pub(crate) fn resolve_class_like_word(&self, name: Word) -> Option<Word> {
        if self.class_likes.contains_key(&name) {
            return Some(name);
        }

        if self.class_like_aliases.is_empty() {
            return None;
        }

        self.class_like_aliases.get(&name).copied()
    }

    #[inline]
    pub(crate) fn get_class_like_by_word(&self, name: Word) -> Option<&ClassLikeMetadata> {
        if let Some(metadata) = self.class_likes.get(&name) {
            return Some(metadata);
        }

        if self.class_like_aliases.is_empty() {
            return None;
        }

        self.class_like_aliases.get(&name).and_then(|actual| self.class_likes.get(actual)).map(|metadata| &**metadata)
    }

    #[inline]
    fn get_method_by_words(&self, class: Word, method: Word) -> Option<&FunctionLikeMetadata> {
        if let Some(metadata) = self.function_likes.get(&(class, method)) {
            return Some(metadata);
        }

        if self.class_like_aliases.is_empty() {
            return None;
        }

        let actual = self.class_like_aliases.get(&class)?;
        self.function_likes.get(&(*actual, method)).map(|metadata| &**metadata)
    }

    /// The key of the class-like `name` names in `class_likes` and every map of class-likes, as [`Symbols::class_key`]
    /// gives it, spec section 24: a PHP# class-like's exact name, as [`class_like::class_like_key`] gives it, and a
    /// plain PHP one's lowercase name.
    #[inline]
    #[must_use]
    pub fn class_key(&self, name: Word) -> Word {
        self.symbols.class_key(name)
    }

    /// The key the class-like `class`, by any name [`Self::class_key`] keys, holds the method `method` under, as
    /// [`ClassLikeMetadata::method_key`] says: the exact name for one with `exact_names`, and the lowercase name
    /// otherwise, an unknown class-like's included. It reads `exact_names` from the class-like's row, so it decodes
    /// none, and from its metadata only when a write since the rows were made left the row stale or missing.
    #[inline]
    #[must_use]
    pub fn method_key(&self, class: Word, method: Word) -> Word {
        let key = self.class_key(class);
        let exact_names = match self.class_like_rows.get(&key) {
            Some(row) if !self.written_class_likes.contains(&key) => Some(row.exact_names),
            _ => self.get_class_like_by_word(key).map(|metadata| metadata.exact_names),
        };

        if exact_names == Some(true) { method } else { method.to_ascii_lowercase() }
    }

    /// Checks if a class exists in the codebase, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_exists(&self, name: Word) -> bool {
        matches!(self.symbols.get_kind(self.class_key(name)), Some(SymbolKind::Class))
    }

    /// Checks if an interface exists in the codebase, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn interface_exists(&self, name: Word) -> bool {
        matches!(self.symbols.get_kind(self.class_key(name)), Some(SymbolKind::Interface))
    }

    /// Checks if a trait exists in the codebase, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn trait_exists(&self, name: Word) -> bool {
        matches!(self.symbols.get_kind(self.class_key(name)), Some(SymbolKind::Trait))
    }

    /// Checks if an enum exists in the codebase, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn enum_exists(&self, name: Word) -> bool {
        matches!(self.symbols.get_kind(self.class_key(name)), Some(SymbolKind::Enum))
    }

    /// Checks if a class-like (class, interface, trait, or enum) exists, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_like_exists(&self, name: Word) -> bool {
        self.symbols.contains(self.class_key(name))
    }

    /// Checks if a namespace exists, in any case, as PHP finds a namespace.
    #[inline]
    #[must_use]
    pub fn namespace_exists(&self, name: Word) -> bool {
        self.symbols.contains_namespace(name.to_ascii_lowercase())
    }

    /// The import at `span`, then the shortest chain of imports that leads from the namespace it imports back to its
    /// file's namespace, spec section 23, or `None` when no chain leads back.
    #[must_use]
    pub fn import_cycle(&self, span: Span) -> Option<&[NamespaceImportMetadata]> {
        self.import_cycles.get(&span).map(Vec::as_slice)
    }

    /// Whether another class-like of the project or its vendors has the short name of the class-like `name`, compared
    /// without case as PHP compares class names. PHP's built-in class-likes don't count: a `.sharp` file reaches one,
    /// like `Dom\Text`, only through an import, and one file can't import two classes of one short name without an
    /// alias. The prelude's `Sharp\` class-likes do count, as a `.sharp` file reaches them with no import.
    #[must_use]
    pub fn shares_short_name(&self, name: Word) -> bool {
        self.short_names.get(&short_name_key(name.as_bytes())).is_some_and(|count| *count > 1)
    }

    /// The keys in `function_likes` of every method the interop attribute named `mark` gives the PHP function name
    /// `name`, in any case, the method that asks among them.
    #[must_use]
    pub fn interop_namesakes(&self, mark: Word, name: Word) -> &[(Word, Word)] {
        self.interop_names.get(&(mark, name.to_ascii_lowercase())).map_or(&[], Vec::as_slice)
    }

    /// The method of each key in `function_likes` that carries the attribute `attribute`, by any name
    /// [`Self::class_key`] keys, or `None` when no method carries it.
    #[must_use]
    pub fn methods_with_attribute(&self, attribute: Word) -> Option<&HashSet<MethodIdentifier>> {
        self.methods_by_attribute.get(&self.class_key(attribute)).map(|methods| &**methods)
    }

    /// The key of each class-like that declares a method carrying the attribute `attribute`, and of each one below it,
    /// which inherits the method, so a walk of those classes reads no other class-like.
    #[must_use]
    pub fn class_likes_with_method_attribute(&self, attribute: Word) -> WordSet {
        let mut names = WordSet::default();
        for method in self.methods_with_attribute(attribute).into_iter().flatten() {
            let class = self.class_key(method.get_class_name());
            if names.insert(class) {
                names.extend(self.all_class_like_descendants.get(&class).into_iter().flatten());
            }
        }

        names
    }

    /// Checks if a class or trait exists in the codebase, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_or_trait_exists(&self, name: Word) -> bool {
        matches!(self.symbols.get_kind(self.class_key(name)), Some(SymbolKind::Class | SymbolKind::Trait))
    }

    /// Checks if a class or interface exists in the codebase, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_or_interface_exists(&self, name: Word) -> bool {
        matches!(self.symbols.get_kind(self.class_key(name)), Some(SymbolKind::Class | SymbolKind::Interface))
    }

    /// Checks if a method identifier exists in the codebase.
    #[inline]
    #[must_use]
    pub fn method_identifier_exists(&self, method_id: &MethodIdentifier) -> bool {
        let class = self.class_key(method_id.get_class_name());
        let method_key = self.method_key(class, method_id.get_method_name());
        self.get_method_by_words(class, method_key).is_some()
    }

    /// Checks if a global function exists in the codebase (case-insensitive).
    #[inline]
    #[must_use]
    pub fn function_exists(&self, name: Word) -> bool {
        self.function_likes.contains_key(&(empty_word(), name.to_ascii_lowercase()))
    }

    /// Checks if a global constant exists in the codebase.
    /// The namespace part is case-insensitive, but the constant name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn constant_exists(&self, name: Word) -> bool {
        self.constants.contains_key(&constant_key(name))
    }

    /// Checks if a method exists on a class-like, including inherited methods (case-insensitive, and exact for a
    /// class-like with `exact_names`).
    #[inline]
    #[must_use]
    pub fn method_exists(&self, class: Word, method: Word) -> bool {
        self.get_class_like(class).is_some_and(|meta| meta.appearing_method_ids.contains_key(&meta.method_key(method)))
    }

    /// Checks if a property exists on a class-like, including inherited properties.
    /// The class is found by [`Self::class_key`], and the property name is case-sensitive.
    /// Sees real declarations only; magic `@property*` tags are reachable through
    /// `ClassLikeMetadata::magic_property_ids`.
    #[inline]
    #[must_use]
    pub fn property_exists(&self, class: Word, property: Word) -> bool {
        self.get_class_like(class).is_some_and(|meta| meta.appearing_property_ids.contains_key(&property))
    }

    /// Checks if a magic `@property*` exists on a class-like, including inherited tags.
    /// The class is found by [`Self::class_key`], and the property name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn magic_property_exists(&self, class: Word, property: Word) -> bool {
        self.get_class_like(class).is_some_and(|meta| meta.magic_property_ids.contains_key(&property))
    }

    /// Checks if a class constant or enum case exists on a class-like.
    /// The class is found by [`Self::class_key`], and the constant or case name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn class_constant_exists(&self, class: Word, constant: Word) -> bool {
        self.get_class_like(class)
            .is_some_and(|meta| meta.constants.contains_key(&constant) || meta.enum_cases.contains_key(&constant))
    }

    /// Retrieves metadata for a class, by [`Self::class_key`].
    /// Returns `None` if the name doesn't correspond to a class.
    #[inline]
    #[must_use]
    pub fn get_class(&self, name: Word) -> Option<&ClassLikeMetadata> {
        self.get_class_like(name).filter(|metadata| metadata.kind.is_class())
    }

    /// Retrieves metadata for an interface, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn get_interface(&self, name: Word) -> Option<&ClassLikeMetadata> {
        self.get_class_like(name).filter(|metadata| metadata.kind.is_interface())
    }

    /// Retrieves metadata for a trait, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn get_trait(&self, name: Word) -> Option<&ClassLikeMetadata> {
        self.get_class_like(name).filter(|metadata| metadata.kind.is_trait())
    }

    /// Retrieves metadata for an enum, by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn get_enum(&self, name: Word) -> Option<&ClassLikeMetadata> {
        self.get_class_like(name).filter(|metadata| metadata.kind.is_enum())
    }

    /// Whether a value of `class` never changes, spec section 13: an enum, an enum whose cases carry data, a case of
    /// one, or a struct. Such a value is readonly wherever `readonly` is asked for, so `readonly` before it changes
    /// nothing.
    #[must_use]
    pub fn never_changes(&self, class: &ClassLikeMetadata) -> bool {
        class.kind.is_enum()
            || class.flags.is_struct()
            || class.flags.is_enum_case_class()
            || class.permitted_inheritors.iter().flatten().any(|case| {
                self.get_class_like(*case)
                    .is_some_and(|case| case.flags.is_enum_case_class() && case.direct_parent_class == Some(class.name))
            })
    }

    /// Retrieves metadata for any class-like structure, by [`Self::class_key`]: a PHP# one only by its exact name, and
    /// a plain PHP one in any case.
    #[inline]
    #[must_use]
    pub fn get_class_like(&self, name: Word) -> Option<&ClassLikeMetadata> {
        self.get_class_like_by_word(self.class_key(name))
    }

    /// Retrieves metadata for a global function (case-insensitive).
    #[inline]
    #[must_use]
    pub fn get_function(&self, name: Word) -> Option<&FunctionLikeMetadata> {
        self.function_likes.get(&(empty_word(), name.to_ascii_lowercase())).map(|metadata| &**metadata)
    }

    /// Whether [`Self::get_method`] finds the method, which decodes none.
    #[must_use]
    pub fn declares_method(&self, class: Word, method: Word) -> bool {
        let class = self.class_key(class);
        let method = self.method_key(class, method);

        self.function_likes.contains_key(&(class, method))
            || self
                .class_like_aliases
                .get(&class)
                .is_some_and(|actual| self.function_likes.contains_key(&(*actual, method)))
    }

    /// Retrieves metadata for a method: the class by [`Self::class_key`], and the method by [`Self::method_key`].
    #[inline]
    #[must_use]
    pub fn get_method(&self, class: Word, method: Word) -> Option<&FunctionLikeMetadata> {
        let class = self.class_key(class);
        self.get_method_by_words(class, self.method_key(class, method))
    }

    /// Retrieves metadata for a closure or arrow function by its synthetic
    /// name (e.g. `{closure:src/foo.php:12:5}`).
    #[inline]
    #[must_use]
    pub fn get_closure(&self, synthetic_name: &Word) -> Option<&FunctionLikeMetadata> {
        self.function_likes.get(&(empty_word(), *synthetic_name)).map(|metadata| &**metadata)
    }

    /// Retrieves metadata for a closure declared at the given file and span.
    /// Convenience wrapper that rebuilds the synthetic name and delegates to
    /// [`Self::get_closure`].
    #[inline]
    #[must_use]
    pub fn get_closure_at(&self, file: &File, span: Span) -> Option<&FunctionLikeMetadata> {
        let name = crate::build_synthetic_name("closure", file, span);
        self.get_closure(&name)
    }

    /// The name of the method `class` has whose name differs from `method` only in case, for the error a call of
    /// `method` gets on a class-like with `exact_names`, which finds a method only as declared, spec section 24. It is
    /// the name the class answers to, so a trait's method under an alias is the alias. Of twins, as `total` and
    /// `Total`, the one that sorts first.
    #[must_use]
    pub fn get_method_name_in_another_case(&self, class: Word, method: Word) -> Option<Word> {
        let class_meta = self.get_class_like(class).filter(|class_meta| class_meta.exact_names)?;

        class_meta
            .appearing_method_ids
            .keys()
            .filter(|key| **key != method && key.as_bytes().eq_ignore_ascii_case(method.as_bytes()))
            .min_by_key(|key| key.as_bytes())
            .copied()
    }

    /// Retrieves method metadata by `MethodIdentifier`.
    #[inline]
    #[must_use]
    pub fn get_method_by_id(&self, method_id: &MethodIdentifier) -> Option<&FunctionLikeMetadata> {
        self.get_method(method_id.get_class_name(), method_id.get_method_name())
    }

    /// Retrieves the declaring method metadata, following the inheritance chain.
    /// This finds where the method is actually implemented.
    #[inline]
    #[must_use]
    pub fn get_declaring_method(&self, class: Word, method: Word) -> Option<&FunctionLikeMetadata> {
        let declaring_method_id = self.get_declaring_method_identifier(&MethodIdentifier::new(class, method));
        self.get_method(declaring_method_id.get_class_name(), declaring_method_id.get_method_name())
    }

    /// Retrieves the constructor `parent::__construct` reaches from `class`: the one its direct parent class declares
    /// or inherits.
    #[inline]
    #[must_use]
    pub fn get_parent_constructor(&self, class: Word) -> Option<&FunctionLikeMetadata> {
        let parent = self.get_class_like(class)?.direct_parent_class?;
        let constructor = self.get_class_like(parent)?.declaring_method_ids.get(&word("__construct"))?;

        self.get_method_by_id(constructor)
    }

    /// The return type a plain PHP method that the method `method` of `class_like` overrides or implements declares,
    /// such as `JsonSerializable::jsonSerialize(): mixed`, which PHP requires its override to declare too. None when no
    /// such method declares one. A trait's method counts only when it is abstract, since PHP checks a class's method
    /// against no other method of a trait it uses.
    #[must_use]
    pub fn get_overridden_php_result(&self, class_like: &ClassLikeMetadata, method: Word) -> Option<&TypeMetadata> {
        class_like.overridden_method_ids.get(&class_like.method_key(method)).and_then(|overridden| {
            overridden
                .iter()
                .filter_map(|parent| {
                    Some((self.get_class_like_by_word(parent.get_class_name())?, self.get_method_by_id(parent)?))
                })
                .filter(|(owner, parent)| {
                    !parent.flags.is_sharp()
                        && (!owner.kind.is_trait()
                            || parent.method_metadata.as_ref().is_some_and(|method| method.is_abstract))
                })
                .find_map(|(_, parent)| parent.return_type_declaration_metadata.as_ref())
        })
    }

    /// Retrieves the traits of default bodies a PHP# class-like uses itself, spec section 22: the trait of each
    /// interface its header names, or one of those extends, that has default bodies and that its parent class does not
    /// already implement, in name order. The populator merges them, and the bridge writes them in the class's `use`.
    #[must_use]
    pub fn get_defaults_traits(&self, class_like: &ClassLikeMetadata) -> Vec<&ClassLikeMetadata> {
        let parent = class_like.direct_parent_class.and_then(|parent| self.get_class_like_by_word(parent));
        let mut interfaces: Vec<Word> = Vec::new();
        for interface in &class_like.direct_parent_interfaces {
            interfaces.push(*interface);
            if let Some(metadata) = self.get_class_like_by_word(*interface) {
                interfaces.extend(metadata.all_parent_interfaces.iter().copied());
            }
        }
        interfaces.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        interfaces.dedup();

        interfaces
            .into_iter()
            .filter(|interface| !parent.is_some_and(|parent| parent.all_parent_interfaces.contains(interface)))
            .filter_map(|interface| self.get_interface(interface))
            .filter_map(|interface| self.get_trait(defaults_trait_name(interface.original_name.as_bytes())))
            .collect()
    }

    /// Retrieves the interface whose default bodies `class_like` holds, when it is such a trait, spec section 22. A
    /// message names the interface, which PHP# code writes, for the trait, which it never names.
    #[must_use]
    pub fn get_defaults_interface(&self, class_like: &ClassLikeMetadata) -> Option<&ClassLikeMetadata> {
        if !class_like.kind.is_trait() || !class_like.flags.is_sharp() {
            return None;
        }

        let interface = class_like.original_name.as_bytes().strip_suffix(DEFAULTS_TRAIT_SUFFIX)?;

        self.get_interface(word(interface))
    }

    /// Retrieves metadata for any function-like construct (function, method, or closure).
    /// This is a convenience method that delegates to the appropriate getter based on the identifier type.
    #[inline]
    #[must_use]
    pub fn get_function_like(
        &self,
        identifier: &crate::identifier::function_like::FunctionLikeIdentifier,
    ) -> Option<&FunctionLikeMetadata> {
        use crate::identifier::function_like::FunctionLikeIdentifier;
        match identifier {
            FunctionLikeIdentifier::Function(name) => self.get_function(*name),
            FunctionLikeIdentifier::Method(class, method) => self.get_method(*class, *method),
            FunctionLikeIdentifier::Closure(name) => self.get_closure(name),
        }
    }

    /// The method or function `identifier` as a PHP# caller sees it when its `extern` line states its signature, spec
    /// section 23: the line's parameters and return type, which the call is checked against.
    #[must_use]
    pub fn get_extern_signature(
        &self,
        identifier: &crate::identifier::function_like::FunctionLikeIdentifier,
    ) -> Option<&FunctionLikeMetadata> {
        use crate::identifier::function_like::FunctionLikeIdentifier;
        let key = match identifier {
            FunctionLikeIdentifier::Function(name) => (empty_word(), name.to_ascii_lowercase()),
            FunctionLikeIdentifier::Method(class, method) => {
                let class = self.class_key(*class);

                (class, self.method_key(class, *method))
            }
            FunctionLikeIdentifier::Closure(_) => return None,
        };

        self.extern_signatures.get(&key).map(|metadata| &**metadata)
    }

    /// Retrieves metadata for a global constant.
    /// Namespace lookup is case-insensitive, constant name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn get_constant(&self, name: Word) -> Option<&ConstantMetadata> {
        self.constants.get(&constant_key(name)).map(|constant| &**constant)
    }

    /// Retrieves the constant an unqualified read reaches, as PHP finds it: `resolved`, the name in the reading file's
    /// namespace, or else the global constant named `written`, as the code wrote it.
    #[inline]
    #[must_use]
    pub fn get_constant_or_global(&self, resolved: Word, written: Word) -> Option<&ConstantMetadata> {
        self.get_constant(resolved).or_else(|| self.get_constant(written))
    }

    /// The declaration name span of a top-level symbol named `name`: a
    /// class-like (class/interface/trait/enum), a function, or a constant.
    ///
    /// Prefers the symbol's name span over its full declaration span, so callers
    /// land on the identifier rather than the whole declaration body. The lookup
    /// is case-insensitive, like every symbol lookup here.
    #[inline]
    #[must_use]
    pub fn span_of(&self, name: Word) -> Option<Span> {
        if let Some(meta) = self.get_class_like(name) {
            return Some(meta.name_span.unwrap_or(meta.span));
        }

        if let Some(meta) = self.get_function(name) {
            return Some(meta.name_span.unwrap_or(meta.span));
        }

        self.get_constant(name).map(|meta| meta.span)
    }

    /// Records the name of the scanned file `file`, when it is a host or a vendored file, whether the standard library
    /// holds it, whether it is a test file or one of the project's own, and the dev-only packages it can't use.
    pub(crate) fn add_file(&mut self, file: &File) {
        if !file.dev_packages.is_empty() {
            self.dev_packages.insert(file.id, file.dev_packages.to_vec());
        }
        if matches!(file.file_type, FileType::Host | FileType::Vendored) {
            self.file_names.insert(file.id, word(&file.name));
        }
        if file.is_standard_library {
            self.standard_library_files.insert(file.id);
        }
        if file.folder_namespace == Some(FolderNamespace::Test) {
            self.test_files.insert(file.id);
        }
        if file.is_application {
            self.application_files.insert(file.id);
        }
    }

    /// Reads the file `file_id` for its uses alone.
    pub fn read_for_uses(&mut self, file_id: FileId) {
        self.uses_only_files.insert(file_id);
    }

    /// Names the file `file_id` `name`, its path from the workspace, as a codebase another workspace scanned names it by
    /// its path there: the standard library's codex names each library file by its path in the library's package.
    pub fn name_file(&mut self, file_id: FileId, name: &[u8]) {
        self.file_names.insert(file_id, word(name));
    }

    /// The name of the host or vendored file `file_id`, its path from the workspace, as `app/Shop/Cart.sharp`.
    #[inline]
    #[must_use]
    pub fn file_name(&self, file_id: FileId) -> Option<Word> {
        self.file_names.get(&file_id).copied()
    }

    /// The folder of the host or vendored file `file_id`, as `app/Shop` for `app/Shop/Cart.sharp`.
    #[inline]
    #[must_use]
    pub fn folder(&self, file_id: FileId) -> Option<Word> {
        let name = self.file_name(file_id)?;
        let name = name.as_bytes();

        Some(word(name.iter().rposition(|byte| *byte == b'/').map_or(&name[..0], |separator| &name[..separator])))
    }

    /// Whether the standard library, the PHP# Composer package, holds the file `file_id`.
    #[inline]
    #[must_use]
    pub fn is_standard_library_file(&self, file_id: FileId) -> bool {
        self.standard_library_files.contains(&file_id)
    }

    /// Whether the file `file_id` is a test file, one of a folder `composer.json` lists under `autoload-dev`.
    #[inline]
    #[must_use]
    pub fn is_test_file(&self, file_id: FileId) -> bool {
        self.test_files.contains(&file_id)
    }

    /// Whether `class` is a test class, spec section 32: it declares or inherits a method marked `[Test]`, the standard
    /// library's `Sharp.Testing.Test`, which a test runner runs on a new object whose services the container fills.
    #[must_use]
    pub fn is_test_class(&self, class: Word) -> bool {
        let Some(metadata) = self.get_class_like(class) else {
            return false;
        };
        std::iter::once(metadata.name).chain(metadata.all_parent_classes.iter().copied()).any(|name| {
            self.get_class_like(name).is_some_and(|declaring| {
                declaring.methods.iter().any(|method| {
                    self.get_method(declaring.name, *method).is_some_and(|method| {
                        method
                            .attributes
                            .iter()
                            .any(|attribute| attribute.name.as_bytes().eq_ignore_ascii_case(b"Sharp\\Testing\\Test"))
                    })
                })
            })
        })
    }

    /// Whether the file `file_id` is one of an application's own, of a folder whose nearest `composer.json` does not say
    /// `"type": "library"`.
    #[inline]
    #[must_use]
    pub fn is_application_file(&self, file_id: FileId) -> bool {
        self.application_files.contains(&file_id)
    }

    /// The dev-only package that installs the file `declared_in`, when the production PHP# file `user`
    /// can't use what it declares, since a production install leaves the package out, spec section 5. None for the
    /// standard library, which belongs to the `sharp` that runs, wherever it lies.
    #[must_use]
    pub fn dev_package(&self, user: FileId, declared_in: FileId) -> Option<&DevPackage> {
        if self.is_standard_library_file(declared_in) {
            return None;
        }

        let packages = self.dev_packages.get(&user)?;
        let name = self.file_name(declared_in)?;

        packages.iter().find(|package| name.as_bytes().starts_with(&package.folder))
    }

    /// The folder whose classes, functions and constants of PHP's root namespace `declaration` gives its namespace, spec
    /// section 23: the folder of the plain PHP library's class, function or constant it names, as Laravel's
    /// `Illuminate/Foundation` for `abort`, or for one of PHP's built-ins the extension that builds it in, as the
    /// prelude's `imagick` stub for `Imagick`. None when it names none, as for a class PHP# declares, a name in a
    /// namespace, a built-in the standard library's files reach, and a name nothing has.
    #[must_use]
    pub fn extern_namespace_folder(&self, declaration: &ExternNamespaceMetadata) -> Option<Word> {
        let name = declaration.name;
        if name.as_bytes().contains(&b'\\') {
            return None;
        }
        let (span, built_in) =
            self.root_class(name).or_else(|| self.root_function(name)).or_else(|| self.root_constant(name))?;

        self.root_folder(span, built_in)
    }

    /// The namespace an `extern namespace` line gives the library's function, constant or class `name` of PHP's root
    /// namespace, spec section 23: the line's that names a class, function or constant of the same folder, as
    /// `Illuminate\Foundation` for `abort` after `extern namespace Illuminate.Foundation for abort;`, and for `now`
    /// beside it. A function's name reads first, then a constant's, then a class's. None for a name a line gives no
    /// namespace, and for a built-in the standard library's files reach.
    #[must_use]
    pub fn extern_namespace_of(&self, name: Word) -> Option<Word> {
        if name.as_bytes().contains(&b'\\') {
            return None;
        }
        let (span, built_in) =
            self.root_function(name).or_else(|| self.root_constant(name)).or_else(|| self.root_class(name))?;
        let folder = self.root_folder(span, built_in)?;

        self.extern_namespaces
            .iter()
            .find(|declaration| self.extern_namespace_folder(declaration) == Some(folder))
            .map(|declaration| declaration.namespace)
    }

    /// The folder of the root declaration at `span`: its file's folder, or for one of PHP's built-ins, which has no file
    /// name, the stub of its extension, which declares every root name of that extension.
    #[must_use]
    pub fn root_folder(&self, span: Span, built_in: bool) -> Option<Word> {
        self.folder(span.file_id).or_else(|| built_in.then(|| word(format!("built-in {}", span.file_id).as_bytes())))
    }

    /// Where the plain PHP class `name` of PHP's root namespace is declared, and whether PHP builds it in. None for a
    /// class PHP# declares, and for a built-in the standard library's files reach, which no `extern namespace` line
    /// gives a namespace.
    pub(crate) fn root_class(&self, name: Word) -> Option<(Span, bool)> {
        let class_like = self
            .get_class_like(name)
            .filter(|class_like| !class_like.flags.is_sharp() && !class_like.flags.is_module())?;
        let built_in = class_like.flags.is_built_in();
        let reached = built_in && mago_names::standard_library_reaches_class(name.as_bytes());

        (!reached).then_some((class_like.span, built_in))
    }

    /// [`Self::root_class`] for a function.
    fn root_function(&self, name: Word) -> Option<(Span, bool)> {
        let function = self.get_function(name)?;
        let built_in = function.flags.is_built_in();
        let reached = built_in && mago_names::standard_library_reaches_function(name.as_bytes());

        (!reached).then_some((function.span, built_in))
    }

    /// [`Self::root_class`] for a constant.
    fn root_constant(&self, name: Word) -> Option<(Span, bool)> {
        let constant = self.get_constant(name)?;
        let built_in = constant.flags.is_built_in();
        let reached = built_in && mago_names::standard_library_reaches_constant(name.as_bytes());

        (!reached).then_some((constant.span, built_in))
    }

    /// The `extern` declaration a use of `member` (empty for a function's own name) that `class` (empty for a function)
    /// declares falls under, spec section 29: the member's line, which overrides the class's, then the class's. Nothing
    /// passes from another class, so a member a class inherits takes the line of the class that declares it, as
    /// [`Self::extern_of_method`] finds it. A function in a namespace is declared as `extern Pdf.render`, which the
    /// binder reads as a class and its member, spec section 23, and so is one a library declares in PHP's root
    /// namespace, through the namespace an `extern namespace` line gives it, as `extern Foundation.now` declares
    /// Laravel's `now()` after `extern namespace Foundation for now;`.
    #[must_use]
    pub fn extern_of(&self, class: Word, member: Word) -> Option<&ExternMetadata> {
        let declared = |key: (Word, Word)| self.externs.get(&key).and_then(|declarations| declarations.first());
        if class.is_empty() {
            return declared((empty_word(), member)).or_else(|| {
                let name = member.as_bytes();
                match name.iter().rposition(|byte| *byte == b'\\') {
                    Some(separator) => declared((word(&name[..separator]), word(&name[separator + 1..]))),
                    None => declared((self.extern_namespace_of(member)?.to_ascii_lowercase(), member)),
                }
            });
        }

        // A class is found by its key, spec section 24, and an `extern` names a plain PHP class in lowercase.
        let named = self.class_key(class).to_ascii_lowercase();

        declared((named, member)).or_else(|| declared((named, empty_word())))
    }

    /// The `extern` declaration a call of `method` falls under, spec section 29: a call runs the body of
    /// `declaring_class`, the class, trait or interface that declares the method, as a facade's docblock `@method`
    /// declares one on the facade, so that class's line for the method, or else its line for the whole class, declares
    /// the call's effects, as [`Self::extern_of`] finds them.
    #[must_use]
    pub fn extern_of_method(&self, declaring_class: Word, method: Word) -> Option<&ExternMetadata> {
        self.extern_of(declaring_class, ascii_lowercase_word(method.as_bytes()))
    }

    /// What the `extern` line `declaration` declares, keyed as `class_likes` keys a class and `function_likes` a method
    /// or a function, spec section 29: `(class, "")`, `(class, method)` for a method the class itself declares, or
    /// `("", function)`. `extern Pdf.render` after `import Vendor.Pdf;` declares the function `Vendor\Pdf\render`, and
    /// `extern Foundation.now` the `now` of PHP's root namespace that an `extern namespace` line gives
    /// `Illuminate\Foundation`, spec section 23. None when it declares nothing that exists.
    #[must_use]
    pub fn extern_declaration(&self, declaration: &ExternMetadata) -> Option<(Word, Word)> {
        let (class, member) = declaration.target;
        let declared = |key: (Word, Word)| self.function_likes.contains_key(&key).then_some(key);
        if class.is_empty() {
            return declared(declaration.target);
        }
        if self.class_likes.contains_key(&class) {
            return if member.is_empty() { Some(declaration.target) } else { declared(declaration.target) };
        }

        declared((empty_word(), ascii_lowercase_word(&[class.as_bytes(), b"\\", member.as_bytes()].concat()))).or_else(
            || {
                let namespace = self.extern_namespace_of(member)?;

                namespace.as_bytes().eq_ignore_ascii_case(class.as_bytes()).then_some(())?;
                declared((empty_word(), member))
            },
        )
    }

    /// Retrieves metadata for a class constant.
    /// The class is found by [`Self::class_key`], and the constant name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn get_class_constant(&self, class: Word, constant: Word) -> Option<&ClassLikeConstantMetadata> {
        self.get_class_like(class).and_then(|meta| meta.constants.get(&constant))
    }

    /// Retrieves metadata for an enum case.
    #[inline]
    #[must_use]
    pub fn get_enum_case(&self, class: Word, case: Word) -> Option<&EnumCaseMetadata> {
        self.get_class_like(class).and_then(|meta| meta.enum_cases.get(&case))
    }

    /// Retrieves metadata for a property directly from the class where it's declared.
    /// The class is found by [`Self::class_key`], and the property name is case-sensitive.
    /// Sees real declarations only; magic `@property*` tags are reachable through
    /// `ClassLikeMetadata::magic_property_ids`.
    #[inline]
    #[must_use]
    pub fn get_property(&self, class: Word, property: Word) -> Option<&PropertyMetadata> {
        self.get_class_like(class)?.properties.get(&property)
    }

    /// Retrieves magic `@property*` metadata declared directly on a class-like.
    /// The class is found by [`Self::class_key`], and the property name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn get_magic_property(&self, class: Word, property: Word) -> Option<&PropertyMetadata> {
        self.get_class_like(class)?.magic_properties.get(&property)
    }

    /// Retrieves the property metadata, potentially from a parent class if inherited.
    #[inline]
    #[must_use]
    pub fn get_declaring_property(&self, class: Word, property: Word) -> Option<&PropertyMetadata> {
        let declaring_class = self.get_class_like(class)?.declaring_property_ids.get(&property)?;
        self.class_likes.get(declaring_class)?.properties.get(&property)
    }

    /// Whether the engine holds `member`, which `class` declares, to the namespace of `class`, spec section 5: a
    /// member written `internal`, or a `public` one of an `internal` class, unless it replaces a member of a parent
    /// class or an interface that reaches further, through which code reaches it. The lowering sets the engine's flag
    /// from it, and the analyzer refuses the reach the engine refuses.
    #[must_use]
    pub fn is_held_to_namespace(&self, class: Word, member: Member) -> bool {
        let Some(metadata) = self.get_class_like(class) else {
            return false;
        };
        let Some((flags, public)) = self.own_member(class, member) else {
            return false;
        };

        flags.is_internal_reach()
            || (public
                && metadata.flags.is_internal_reach()
                && !metadata.all_parent_classes.iter().chain(&metadata.all_parent_interfaces).any(|ancestor| {
                    self.own_member(*ancestor, member).is_some() && !self.is_held_to_namespace(*ancestor, member)
                }))
    }

    /// The flags of `member` as `class` itself declares it, and whether it is `public`, or none when `class` doesn't. The
    /// codex keeps an `extern` property as a magic property, spec section 14.3.
    fn own_member(&self, class: Word, member: Member) -> Option<(MetadataFlags, bool)> {
        match member {
            Member::Method(name) => self.get_method(class, name).map(|method| {
                (method.flags, method.method_metadata.as_ref().is_some_and(|metadata| metadata.visibility.is_public()))
            }),
            Member::Property(name) => self
                .get_property(class, name)
                .or_else(|| self.get_magic_property(class, name))
                .map(|property| (property.flags, property.read_visibility.is_public())),
            Member::Constant(name) => {
                self.get_class_constant(class, name).map(|constant| (constant.flags, constant.visibility.is_public()))
            }
        }
    }

    /// Whether `class` declares the `parse` spec section 10 gives a struct or a PHP# class, whatever its backing, rather
    /// than one it declares, inherits from a parent that declares one, or none: the codex marks each method it makes
    /// `GENERATED`.
    #[must_use]
    pub fn generates_parse(&self, class: Word) -> bool {
        let Some(metadata) = self.get_class_like(class) else {
            return false;
        };

        self.get_declaring_method_class(class, word("parse")) == Some(metadata.name)
            && self.get_method(class, word("parse")).is_some_and(|parse| parse.flags.contains(MetadataFlags::GENERATED))
    }

    /// Whether `class` has the `parse` spec section 10 gives a struct or a PHP# class, which reads a `Map<string, Any?>`
    /// or an object, as [`Self::generates_parse`] says. A backed struct's reads its value instead.
    #[must_use]
    pub fn parses(&self, class: Word) -> bool {
        self.generates_parse(class)
            && self.get_class_like(class).is_some_and(|metadata| metadata.struct_backing_type.is_none())
    }

    /// The family above `class`, spec section 10: the parent class, interface or enum marked `[Tag]` whose `parse`
    /// builds `class` by its `[Key]`. None for a class-like with none above it, a family itself included.
    #[must_use]
    pub fn family_of(&self, class: &ClassLikeMetadata) -> Option<&ClassLikeMetadata> {
        class
            .all_parent_classes
            .iter()
            .chain(&class.all_parent_interfaces)
            .filter_map(|parent| self.get_class_like(*parent))
            .find(|parent| parent.tag_key(self).is_some())
    }

    /// The class whose table holds the rows of `class`, spec section 25: `class` itself with `[Table]`, or else the
    /// parent that has `[Table]` and `[Tag]`, a family of one table.
    #[must_use]
    pub fn table_class<'codebase>(
        &'codebase self,
        class: &'codebase ClassLikeMetadata,
    ) -> Option<&'codebase ClassLikeMetadata> {
        let table = word("Sharp\\Data\\Table");
        if class.has_attribute(self, table) {
            return Some(class);
        }

        class
            .all_parent_classes
            .iter()
            .filter_map(|parent| self.get_class_like(*parent))
            .find(|parent| parent.is_tagged() && parent.has_attribute(self, table))
    }

    /// The names a row of the table family `class` may have in its tag's column, each with the class it is read as:
    /// `class` itself when it is one a row is read as, then each variant below it.
    #[must_use]
    pub fn row_classes<'codebase>(
        &'codebase self,
        class: &'codebase ClassLikeMetadata,
    ) -> Vec<(&'codebase [u8], &'codebase ClassLikeMetadata)> {
        let own = class.is_variant_kind().then(|| (self.variant_name(class), class));

        own.into_iter().chain(self.variants(class)).filter_map(|(name, variant)| Some((name?, variant))).collect()
    }

    /// The name the variant `variant` of a family goes by, spec section 10, by which its family's `parse` and `withTag`
    /// find it and which its encoding writes: a backed machine's case's value, spec section 20.2, and the name
    /// `[Key("…")]` gives any other variant. None for a variant with neither, which the analyzer refuses.
    #[must_use]
    pub fn variant_name<'codebase>(&'codebase self, variant: &'codebase ClassLikeMetadata) -> Option<&'codebase [u8]> {
        self.machine_value(variant).or_else(|| self.attribute_text(variant.attribute(b"Sharp\\Key")?, 0, b"name"))
    }

    /// The name of the MCP tool `method` is, spec section 29, or `None` when it is not marked `[McpTool]`: what the
    /// attribute's `name` says, and else the method's own.
    #[must_use]
    pub fn mcp_tool_name<'codebase>(
        &'codebase self,
        method: &'codebase FunctionLikeMetadata,
    ) -> Option<&'codebase [u8]> {
        let attribute = method.attributes.iter().find(|found| found.name.as_bytes() == b"Sharp\\Net\\McpTool")?;

        Some(self.attribute_text(attribute, 1, b"name").unwrap_or(method.original_name.as_bytes()))
    }

    /// The string the attribute's argument at `position`, or the one `name` names, gives, spec sections 1 and 10: a
    /// literal string, or the value of the class constant or the namespace's constant it names, as `"return_url"` of
    /// `Key("return_url")`, `Key(name: "return_url")` and `Key(Order.RETURN_URL)` where `Order.RETURN_URL` is that
    /// string. None for an argument that gives no string the codebase knows, and for one the attribute leaves out.
    #[must_use]
    pub fn attribute_text<'codebase>(
        &'codebase self,
        attribute: &'codebase AttributeMetadata,
        position: usize,
        name: &[u8],
    ) -> Option<&'codebase [u8]> {
        match attribute.argument(position, name)? {
            ConstantExpression::String(text) => Some(text.as_bytes()),
            ConstantExpression::MemberRead(class, member, span) => {
                self.member_value(*class, *member, *span)?.get_literal_string_value()
            }
            _ => None,
        }
    }

    /// The texts of the list an attribute's argument at `position`, or the one `name` names, writes, as
    /// `additionalProperties: ["day"]` of `Index`. Empty for an argument the attribute leaves out.
    #[must_use]
    pub fn attribute_texts(&self, attribute: &AttributeMetadata, position: usize, name: &[u8]) -> Vec<String> {
        let Some(ConstantExpression::Array(elements)) = attribute.argument(position, name) else {
            return Vec::new();
        };

        elements
            .iter()
            .filter_map(|(_, element)| match element {
                ConstantExpression::String(text) => Some(text.to_string()),
                ConstantExpression::MemberRead(class, member, span) => self
                    .member_value(*class, *member, *span)?
                    .get_literal_string_value()
                    .map(|text| String::from_utf8_lossy(text).into_owned()),
                _ => None,
            })
            .collect()
    }

    /// Whether the attribute's argument at `position`, or the one `name` names, is `true`: the literal, or a class
    /// constant or a namespace's constant whose value it is, as `omitNull` of `Key(omitNull: true)` and of
    /// `Key(omitNull: Order.OMIT)` where `Order.OMIT` is `true`, spec sections 1 and 10.
    #[must_use]
    pub fn attribute_flag(&self, attribute: &AttributeMetadata, position: usize, name: &[u8]) -> bool {
        match attribute.argument(position, name) {
            Some(ConstantExpression::Bool(value)) => *value,
            Some(ConstantExpression::MemberRead(class, member, span)) => {
                self.member_value(*class, *member, *span).is_some_and(TAtomic::is_true)
            }
            _ => false,
        }
    }

    /// The value, as the type its literal gives, of the class constant or the namespace's constant a PHP#
    /// `class.member` reads, as [`CodebaseMetadata::member_read`] finds it. None for any other member.
    fn member_value(&self, class: Word, member: Word, span: Span) -> Option<&TAtomic> {
        match self.member_read(class, member, span, false) {
            ConstantExpression::ClassConstant(class, member) => {
                self.get_class_constant(class, member)?.inferred_type.as_ref()
            }
            ConstantExpression::Constant(name) => {
                let value = self.get_constant(name)?.inferred_type.as_ref()?;
                value.is_single().then(|| value.get_single())
            }
            _ => None,
        }
    }

    /// What a PHP# `class.member` in an attribute argument reads, spec sections 20 and 23, in the order the lowering
    /// finds a member. A case of an enum whose cases carry data runs as an object, `Tier\Free::instance()`, and a
    /// backed enum's case `as_key` of a map as its value, `Status::Paid->value`, so neither is a constant expression.
    /// Any other member of a class is `class::member`. Where no class has the name, a namespace's constant, as
    /// `Pdf.DEFAULT_DPI` after `import Vendor.Pdf;`, is that constant, and its function no constant expression. A name
    /// that is neither is `class::member`, as its PHP twin is, whose missing class the analyzer reports.
    #[must_use]
    pub fn member_read(&self, class: Word, member: Word, span: Span, as_key: bool) -> ConstantExpression {
        if let Some(class_like) = self.get_class_like(class) {
            let case_object =
                self.get_class_like(word([class.as_bytes(), b"\\", member.as_bytes()].concat())).is_some_and(|case| {
                    case.flags.is_enum_case_class() && case.direct_parent_class == Some(class_like.name)
                });
            let backing_value = as_key && class_like.enum_type.is_some() && self.get_enum_case(class, member).is_some();

            return if case_object || backing_value {
                ConstantExpression::Unsupported(span)
            } else {
                ConstantExpression::ClassConstant(class, member)
            };
        }

        if self.is_member_namespace(class, member, false) {
            let full_name = self.namespace_member(class, member);

            return if self.constant_exists(full_name) {
                ConstantExpression::Constant(full_name)
            } else {
                ConstantExpression::Unsupported(span)
            };
        }

        ConstantExpression::ClassConstant(class, member)
    }

    /// Whether the full name `namespace`, written before `.member` in PHP# code, names a namespace and not a class, spec
    /// section 23: no class has that name, and the file imports it, as `imported` says, or it has a function or a
    /// constant `member`. A reader of scanned metadata, which keeps no names, passes `imported: false`, so a namespace
    /// counts only when it has the member.
    #[must_use]
    pub fn is_member_namespace(&self, namespace: Word, member: Word, imported: bool) -> bool {
        if self.class_like_exists(namespace) {
            return false;
        }
        let full_name = self.namespace_member(namespace, member);

        imported || self.function_exists(full_name) || self.constant_exists(full_name)
    }

    /// The full name PHP gives the function or constant `member` of `namespace`, as the code writes it, spec section 23:
    /// the name inside `namespace` when the namespace declares it, else the bare name of the one of PHP's root namespace
    /// an `extern namespace` line gives `namespace`, as `abort` for `Foundation.abort` after
    /// `import Illuminate.Foundation;` and `extern namespace Foundation for abort;`, else the name inside `namespace`,
    /// which names nothing. The empty namespace, the standard library's `global`, gives the bare name.
    #[must_use]
    pub fn namespace_member(&self, namespace: Word, member: Word) -> Word {
        if namespace.is_empty() {
            return word(member);
        }

        let full_name = word([namespace.as_bytes(), b"\\", member.as_bytes()].concat());
        if self.function_exists(full_name) || self.constant_exists(full_name) {
            return full_name;
        }
        if self
            .extern_namespace_of(member)
            .is_some_and(|given| given.as_bytes().eq_ignore_ascii_case(namespace.as_bytes()))
        {
            return word(member);
        }

        full_name
    }

    /// Whether the machine `class` stores as its case's value, as a backed enum does, spec section 20.2: it is backed,
    /// not marked `[Tag]`, and none of its cases holds data. A machine with a case that holds data stores as a tagged
    /// family.
    #[must_use]
    pub fn stores_as_value(&self, class: Word) -> bool {
        self.class_like_row(class).is_some_and(|row| row.stores_as_value())
    }

    /// Whether the class-like `metadata` is a machine that stores as its case's value, for its row.
    fn machine_stores_as_value(&self, metadata: &ClassLikeMetadata) -> bool {
        let Some(machine) = &metadata.machine else {
            return false;
        };

        metadata.tag_key(self).is_none()
            && machine.cases.iter().all(|case| {
                case.value.is_some()
                    && self
                        .get_class_like(word([metadata.original_name.as_bytes(), b"\\", case.name.as_bytes()].concat()))
                        .is_some_and(|case| case.struct_properties().is_empty())
            })
    }

    /// The value the case `case` of a backed machine is backed by, spec section 20.2. None for any other class-like.
    #[must_use]
    pub fn machine_value(&self, case: &ClassLikeMetadata) -> Option<&[u8]> {
        let machine = self.get_class_like(case.direct_parent_class?)?.machine.as_ref()?;
        let name = case.original_name.as_bytes().rsplit(|byte| *byte == b'\\').next()?;

        machine
            .cases
            .iter()
            .find(|machine_case| machine_case.name.as_bytes() == name)?
            .value
            .as_ref()
            .map(Word::as_bytes)
    }

    /// The variants of the family `family`, spec section 10, in the order of their names: each PHP# class, struct and
    /// enum case below it that is not abstract, with the name [`CodebaseMetadata::variant_name`] gives, or None.
    #[must_use]
    pub fn variants(&self, family: &ClassLikeMetadata) -> Vec<(Option<&[u8]>, &ClassLikeMetadata)> {
        let mut variants: Vec<(Option<&[u8]>, &ClassLikeMetadata)> = self
            .all_class_like_descendants
            .get(&family.name)
            .into_iter()
            .flatten()
            .filter_map(|descendant| self.get_class_like(*descendant))
            .filter(|descendant| descendant.flags.is_sharp() && descendant.is_variant_kind())
            .map(|variant| (self.variant_name(variant), variant))
            .collect();
        variants
            .sort_by(|(a, a_class), (b, b_class)| a.cmp(b).then(a_class.name.as_bytes().cmp(b_class.name.as_bytes())));

        variants
    }

    /// Whether the class `class` is a struct stored as the built-in value its header names, spec section 10, as
    /// `struct Email : string`: `Json.encode` writes its `value`, and a field `parse` reads gives that value to its
    /// `parse`.
    #[must_use]
    pub fn is_backed_struct(&self, class: Word) -> bool {
        self.get_class_like(class).is_some_and(|metadata| metadata.struct_backing_type.is_some())
    }

    /// Whether the class `class` declares a static `parse` of one `string` and a `toString()` that takes no argument
    /// without being a backed struct, spec section 10. That pair stores nothing: `toString()` is display only, so the
    /// checker refuses a stored field of it and names `: string`.
    #[must_use]
    pub fn declares_text_pair(&self, class: Word) -> bool {
        let Some(parse) = self.get_method(class, word("parse")) else {
            return false;
        };
        let Some(to_string) = self.get_method(class, word("toString")) else {
            return false;
        };

        !self.is_backed_struct(class)
            && is_static_method(parse)
            && matches!(parse.parameters.as_slice(), [text] if text.type_metadata.as_ref().is_some_and(|written| written.type_union.is_string()))
            && !is_static_method(to_string)
            && to_string.parameters.iter().all(|parameter| parameter.flags.has_default())
    }

    /// Whether the class `class` declares a static `parse` of one `Any?`, which reads any value, as `JsonValue` does,
    /// spec section 24, so a field `parse` reads gives it the value as it is.
    #[must_use]
    pub fn parses_any_value(&self, class: Word) -> bool {
        self.get_method(class, word("parse")).is_some_and(|parse| {
            is_static_method(parse)
                && matches!(parse.parameters.as_slice(), [value] if value.type_metadata.as_ref().is_some_and(|written| {
                    written.type_union.types.iter().any(|atomic| matches!(atomic, TAtomic::Mixed(mixed) if !mixed.is_non_null()))
                }))
        })
    }

    /// The fields of a PHP# struct's or class's stored form, which its `parse` reads and `Json.encode` writes, spec
    /// section 10: its main constructor's parameters in order, then each other stored property, whatever its write
    /// visibility, so a `private set` one and a machine's are kept: its own, then each one a PHP# ancestor declares,
    /// nearest first, as `fields()` orders them, a private one included, and none a plain PHP ancestor declares. Each
    /// names the class that declares it, whose scope reads and writes it. A computed property stores nothing. A
    /// parameter that declares its property is that property's one field. A property the main constructor sets on
    /// every path, itself or through a parent's constructor its `: super(…)` runs, as a parent's promoted property, may
    /// be left out, and is read once, by the parameter, when a parameter reads its key. Any other
    /// property a parameter's key or another class's property names is a second field of that key, which the struct
    /// check refuses.
    #[must_use]
    pub fn struct_parse_fields(&self, class: Word) -> Vec<ParsedField<'_>> {
        let constructor = self.get_declaring_method(class, word("__construct"));
        let main_class = self.get_declaring_method_class(class, word("__construct"));
        let parameters: Vec<ParsedField<'_>> = constructor
            .into_iter()
            .flat_map(|constructor| {
                constructor.parameters.iter().filter_map(move |parameter| {
                    let r#type = parameter.type_metadata.as_ref().or(parameter.type_declaration_metadata.as_ref())?;
                    let name = parameter.name.0.as_bytes();
                    let name = name.strip_prefix(b"$").unwrap_or(name);
                    let (key, omits_null) = field_key(self, &parameter.attributes, name);

                    Some(ParsedField {
                        name,
                        key,
                        omits_null,
                        r#type: &r#type.type_union,
                        has_default: parameter.flags.has_default(),
                        is_parameter: true,
                        declaring: main_class.unwrap_or(class),
                        span: Some(parameter.name_span),
                    })
                })
            })
            .collect();
        let Some(metadata) = self.get_class_like(class) else {
            return parameters;
        };
        let assigned: WordSet = constructor
            .into_iter()
            .chain(
                metadata.all_parent_classes.iter().filter_map(|parent| self.get_method(*parent, word("__construct"))),
            )
            .filter_map(|constructor| constructor.method_metadata.as_ref())
            .flat_map(|constructor| constructor.assigned_properties.iter().copied())
            .collect();
        let ancestors = std::iter::successors(Some(metadata), |metadata| {
            metadata.direct_parent_class.and_then(|parent| self.get_class_like(parent))
        })
        .take(metadata.all_parent_classes.len() + 1)
        .enumerate()
        .filter(|(depth, ancestor)| *depth == 0 || ancestor.flags.is_sharp())
        .map(|(_, ancestor)| ancestor);
        let mut properties = Vec::new();
        for ancestor in ancestors {
            for property in ancestor.struct_properties() {
                if property.flags.is_promoted_property() && main_class == Some(ancestor.name) {
                    continue;
                }
                let name = property.name.0.as_bytes();
                let name = name.strip_prefix(b"$").unwrap_or(name);
                let Some(r#type) = property.type_metadata.as_ref().or(property.type_declaration_metadata.as_ref())
                else {
                    continue;
                };
                let set_by_constructor = property.flags.is_promoted_property() || assigned.contains(&property.name.0);
                if set_by_constructor && parameters.iter().any(|parameter| parameter.key == name) {
                    continue;
                }
                let (key, omits_null) = field_key(self, &property.attributes, name);

                properties.push(ParsedField {
                    name,
                    key,
                    omits_null,
                    r#type: &r#type.type_union,
                    has_default: property.flags.has_default() || set_by_constructor,
                    is_parameter: false,
                    declaring: ancestor.name,
                    span: property.name_span,
                });
            }
        }

        parameters.into_iter().chain(properties).collect()
    }

    /// Retrieves magic `@property*` metadata, potentially from an inherited tag.
    /// The class is found by [`Self::class_key`], and the property name is case-sensitive.
    #[inline]
    #[must_use]
    pub fn get_declaring_magic_property(&self, class: Word, property: Word) -> Option<&PropertyMetadata> {
        let declaring_class = self.get_class_like(class)?.magic_property_ids.get(&property)?;
        self.class_likes.get(declaring_class)?.magic_properties.get(&property)
    }
    // Type Resolution

    /// Gets the type of a property, resolving it from the declaring class if needed.
    #[inline]
    #[must_use]
    pub fn get_property_type(&self, class: Word, property: Word) -> Option<&TUnion> {
        let declaring_class = self.get_class_like(class)?.declaring_property_ids.get(&property)?;
        let property_meta = self.class_likes.get(declaring_class)?.properties.get(&property)?;
        property_meta.type_metadata.as_ref().map(|tm| &tm.type_union)
    }

    /// Gets the type of a class constant, considering both type hints and inferred types.
    #[must_use]
    pub fn get_class_constant_type(&self, class: Word, constant_name: Word) -> Option<Cow<'_, TUnion>> {
        let class_meta = self.get_class_like(class)?;

        // Check if it's an enum case
        if class_meta.kind.is_enum() && class_meta.enum_cases.contains_key(&constant_name) {
            let atomic = TAtomic::Object(TObject::new_enum_case(class_meta.original_name, constant_name));
            return Some(Cow::Owned(TUnion::from_atomic(atomic)));
        }

        // It's a regular class constant
        let constant_meta = class_meta.constants.get(&constant_name)?;

        // Prefer the type signature if available
        if let Some(type_meta) = constant_meta.type_metadata.as_ref() {
            return Some(Cow::Borrowed(&type_meta.type_union));
        }

        // Fall back to inferred type
        constant_meta.inferred_type.as_ref().map(|atomic| Cow::Owned(TUnion::from_atomic(atomic.clone())))
    }
    // Inheritance Queries

    /// Checks if a child class extends a parent class, each found by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_extends(&self, child: Word, parent: Word) -> bool {
        let parent = self.class_key(parent);
        let Some(metadata) = self.get_class_like(child) else {
            return false;
        };

        if metadata.all_parent_classes.contains(&parent) {
            return true;
        }

        if self.class_like_aliases.is_empty() || self.class_likes.contains_key(&parent) {
            return false;
        }

        self.class_like_aliases.get(&parent).is_some_and(|actual| metadata.all_parent_classes.contains(actual))
    }

    /// Checks if a class implements an interface, each found by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_implements(&self, class: Word, interface: Word) -> bool {
        let interface = self.class_key(interface);
        let Some(metadata) = self.get_class_like(class) else {
            return false;
        };

        if metadata.all_parent_interfaces.contains(&interface) {
            return true;
        }

        if self.class_like_aliases.is_empty() || self.class_likes.contains_key(&interface) {
            return false;
        }

        self.class_like_aliases.get(&interface).is_some_and(|actual| metadata.all_parent_interfaces.contains(actual))
    }

    /// Checks if a class uses a trait, each found by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn class_uses_trait(&self, class: Word, trait_name: Word) -> bool {
        let trait_key = self.class_key(trait_name);
        let Some(metadata) = self.get_class_like(class) else {
            return false;
        };

        if metadata.used_traits.contains(&trait_key) {
            return true;
        }

        if self.class_like_aliases.is_empty() || self.class_likes.contains_key(&trait_key) {
            return false;
        }

        self.class_like_aliases.get(&trait_key).is_some_and(|actual| metadata.used_traits.contains(actual))
    }

    /// Checks if child is an instance of parent (via extends or implements), each found by [`Self::class_key`].
    #[inline]
    #[must_use]
    pub fn is_instance_of(&self, child: Word, parent: Word) -> bool {
        if child == parent {
            return true;
        }

        let child_key = self.class_key(child);
        let parent_key = self.class_key(parent);

        if child_key == parent_key {
            return true;
        }

        let Some(metadata) = self.get_class_like_by_word(child_key) else {
            return false;
        };

        let matches =
            |parent| metadata.name == parent || metadata.instance_of().iter().any(|classes| classes.contains(&parent));

        if matches(parent_key) {
            return true;
        }

        if self.class_like_aliases.is_empty() || self.class_likes.contains_key(&parent_key) {
            return false;
        }

        self.class_like_aliases.get(&parent_key).is_some_and(|actual| matches(*actual))
    }

    /// Checks if the given name is an enum or final class.
    #[inline]
    #[must_use]
    pub fn is_enum_or_final_class(&self, name: Word) -> bool {
        self.get_class_like(name).is_some_and(|meta| meta.kind.is_enum() || meta.flags.is_final())
    }

    /// Checks if a class-like can be part of an intersection.
    /// Generally, only final classes and enums cannot be intersected.
    #[inline]
    #[must_use]
    pub fn is_inheritable(&self, name: Word) -> bool {
        let key = self.class_key(name);
        match self.symbols.get_kind(key) {
            Some(SymbolKind::Class) => self.get_class_like_by_word(key).is_some_and(|meta| !meta.flags.is_final()),
            Some(SymbolKind::Enum) => false,
            Some(SymbolKind::Interface | SymbolKind::Trait) | None => true,
        }
    }

    /// Gets all descendants of a class (recursive).
    #[inline]
    #[must_use]
    pub fn get_class_descendants(&self, class: Word) -> WordSet {
        let class_key = self.class_key(class);
        let class_key = self.resolve_class_like_word(class_key).unwrap_or(class_key);
        let mut all_descendants = WordSet::default();
        let mut queue = vec![&class_key];
        let mut visited = WordSet::default();
        visited.insert(class_key);

        while let Some(current_name) = queue.pop() {
            if let Some(direct_descendants) = self.direct_classlike_descendants.get(current_name) {
                for descendant in direct_descendants {
                    if visited.insert(*descendant) {
                        all_descendants.insert(*descendant);
                        queue.push(descendant);
                    }
                }
            }
        }

        all_descendants
    }

    /// Whether `class` is a PHP# class or struct that is an `Iterable<T>` of its `elements()`, spec section 12: its
    /// header, a PHP# base class's or a PHP# interface's it implements names `Iterable<T>`, which the scanner links as
    /// `IteratorAggregate<int, T>`. A PHP# class whose plain PHP base implements PHP's `IteratorAggregate` is a
    /// `Traversable` of that base's `getIterator()`. An interface asks its classes for `elements()`, so it is none.
    #[must_use]
    pub fn is_sharp_iterable(&self, class: Word) -> bool {
        let iterated = word("iteratoraggregate");
        let names_iterable = |metadata: &ClassLikeMetadata| {
            metadata.flags.is_sharp() && metadata.direct_parent_interfaces.contains(&iterated)
        };
        self.get_class_like(class).is_some_and(|metadata| {
            metadata.flags.is_sharp()
                && metadata.kind.is_class()
                && (names_iterable(metadata)
                    || metadata
                        .all_parent_classes
                        .iter()
                        .chain(&metadata.all_parent_interfaces)
                        .filter_map(|parent| self.get_class_like(*parent))
                        .any(names_iterable))
        })
    }

    /// The classes that declare a real member a PHP# extension member called `name` would hide on a value of type
    /// `receiver`, spec section 26, sorted: the member of that name that a class the value can be declares or
    /// inherits, a method or property, or one a docblock declares with `@method` or `@property`. `__call` and `__get`
    /// declare none. A `List`, `Map`, `Set` or `Iterable` has only the standard library's extension members, spec
    /// section 12. A type parameter
    /// shows its bound, so it has the members its bound's classes have. A class below the type competes with no
    /// extension, which is chosen from the type the code shows.
    #[must_use]
    pub fn get_classes_hidden_by_extension(&self, receiver: &TUnion, name: Word) -> Vec<Word> {
        /// The types a value of type `atomic` shows: a type parameter's bound's, at any depth, or `atomic` itself.
        fn shown(atomic: &TAtomic) -> Vec<&TAtomic> {
            match atomic {
                TAtomic::GenericParameter(parameter) => parameter.constraint.types.iter().flat_map(shown).collect(),
                _ => vec![atomic],
            }
        }

        let property_name = concat_word!(b"$", name);

        let mut classes: Vec<Word> = receiver
            .types
            .iter()
            .flat_map(shown)
            .filter_map(|atomic| match atomic {
                TAtomic::Object(object) => object.get_name(),
                _ => None,
            })
            .filter_map(|name| self.get_class_like(name))
            .filter_map(|class| {
                let method_name = class.method_key(name);
                class
                    .declaring_method_ids
                    .get(&method_name)
                    .map(MethodIdentifier::get_class_name)
                    .or_else(|| {
                        (class.pseudo_methods.contains(&method_name)
                            || class.static_pseudo_methods.contains(&method_name))
                        .then_some(class.name)
                    })
                    .or_else(|| class.declaring_property_ids.get(&property_name).copied())
                    .or_else(|| class.magic_property_ids.get(&property_name).copied())
            })
            .collect();
        classes.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        classes.dedup();

        classes
    }

    /// Gets all ancestors of a class (parents + interfaces).
    #[inline]
    #[must_use]
    pub fn get_class_ancestors(&self, class: Word) -> WordSet {
        let mut ancestors = WordSet::default();
        if let Some(meta) = self.get_class_like(class) {
            ancestors.extend(meta.all_parent_classes.iter().copied());
            ancestors.extend(meta.all_parent_interfaces.iter().copied());
        }
        ancestors
    }

    /// Gets the class where a method is declared (following inheritance).
    #[inline]
    #[must_use]
    pub fn get_declaring_method_class(&self, class: Word, method: Word) -> Option<Word> {
        let class_meta = self.get_class_like(class)?;

        class_meta.declaring_method_ids.get(&class_meta.method_key(method)).map(|method_id| method_id.get_class_name())
    }

    /// Gets the declaring method identifier for a method.
    #[must_use]
    pub fn get_declaring_method_identifier(&self, method_id: &MethodIdentifier) -> MethodIdentifier {
        let Some(class_meta) = self.get_class_like(method_id.get_class_name()) else {
            return *method_id;
        };
        let lowercase_method = class_meta.method_key(method_id.get_method_name());

        if let Some(declaring_method_id) = class_meta.declaring_method_ids.get(&lowercase_method) {
            return *declaring_method_id;
        }

        if class_meta.flags.is_abstract()
            && let Some(overridden) = class_meta.overridden_method_ids.get(&lowercase_method)
            && let Some(first_method_id) = overridden.first()
        {
            return *first_method_id;
        }

        *method_id
    }

    /// Gets the identifier of the function-like `identifier` names where it is declared: the declaring method's for a
    /// method a class may inherit, and `identifier` itself for a function or a closure.
    #[must_use]
    pub fn get_declaring_function_like_identifier(
        &self,
        identifier: &crate::identifier::function_like::FunctionLikeIdentifier,
    ) -> crate::identifier::function_like::FunctionLikeIdentifier {
        use crate::identifier::function_like::FunctionLikeIdentifier;
        match identifier {
            FunctionLikeIdentifier::Method(class, method) => {
                self.get_declaring_method_identifier(&MethodIdentifier::new(*class, *method)).into()
            }
            _ => *identifier,
        }
    }

    /// Checks if a method is overriding a parent method.
    #[inline]
    #[must_use]
    pub fn method_is_overriding(&self, class: Word, method: Word) -> bool {
        self.get_class_like(class).is_some_and(|meta| meta.overridden_method_ids.contains_key(&meta.method_key(method)))
    }

    /// Checks if a method is abstract.
    #[inline]
    #[must_use]
    pub fn method_is_abstract(&self, class: Word, method: Word) -> bool {
        self.get_method(class, method)
            .and_then(|meta| meta.method_metadata.as_ref())
            .is_some_and(|method_meta| method_meta.is_abstract)
    }

    /// Checks if a method is final.
    #[inline]
    #[must_use]
    pub fn method_is_final(&self, class: Word, method: Word) -> bool {
        self.get_method(class, method)
            .and_then(|meta| meta.method_metadata.as_ref())
            .is_some_and(|method_meta| method_meta.is_final)
    }

    /// Gets the effective visibility of a method, taking into account trait alias visibility overrides.
    ///
    /// When a trait method is aliased with a visibility modifier (e.g., `use Trait { method as public aliasedMethod; }`),
    /// the visibility is stored in the class's `trait_visibility_map`. This method checks that map first,
    /// then falls back to the method's declared visibility.
    #[inline]
    #[must_use]
    pub fn get_method_visibility(&self, class: Word, method: Word) -> Option<Visibility> {
        let class_meta = self.get_class_like(class)?;
        let method_key = class_meta.method_key(method);
        let declaring = class_meta.declaring_method_ids.get(&method_key)?;

        // First check if there's a trait visibility override for the trait method the class takes
        if let Some(overridden_visibility) = class_meta.trait_visibility(self, method, declaring.get_class_name()) {
            return Some(overridden_visibility);
        }

        // Fall back to the method's declared visibility, by the key its declaring class gives it
        self.function_likes
            .get(&declaring.get_key())
            .and_then(|meta| meta.method_metadata.as_ref())
            .map(|method_meta| method_meta.visibility)
    }

    /// Gets thrown types for a function-like, including inherited throws.
    #[must_use]
    pub fn get_function_like_thrown_types<'meta>(
        &'meta self,
        class_like: Option<&'meta ClassLikeMetadata>,
        function_like: &'meta FunctionLikeMetadata,
    ) -> &'meta [TypeMetadata] {
        if !function_like.thrown_types.is_empty() {
            return function_like.thrown_types.as_slice();
        }

        if !function_like.kind.is_method() || function_like.flags.is_sharp() {
            return &[];
        }

        let Some(class_like) = class_like else {
            return &[];
        };

        let method_name = &function_like.name;

        if let Some(overridden) = class_like.overridden_method_ids.get(method_name) {
            for parent_method_id in overridden {
                let parent_class_name = parent_method_id.get_class_name();
                if class_like.name == parent_class_name {
                    continue; // Skip self-recursion if the method overrides itself
                }

                let Some(parent_class) = self.class_likes.get(&parent_class_name) else {
                    continue;
                };

                let parent_method_key = (parent_method_id.get_class_name(), parent_method_id.get_method_name());
                if let Some(parent_method) = self.function_likes.get(&parent_method_key) {
                    let thrown = self.get_function_like_thrown_types(Some(parent_class), parent_method);
                    if !thrown.is_empty() {
                        return thrown;
                    }
                }
            }
        }

        &[]
    }

    /// Gets the class where a property is declared.
    /// Sees real declarations only; magic `@property*` tags are reachable through
    /// `ClassLikeMetadata::magic_property_ids`.
    #[inline]
    #[must_use]
    pub fn get_declaring_property_class(&self, class: Word, property: Word) -> Option<Word> {
        let property_name = word(property);
        self.get_class_like(class)?.declaring_property_ids.get(&property_name).copied()
    }

    /// Gets all descendants of a class (recursive).
    #[must_use]
    pub fn get_all_descendants(&self, class: Word) -> WordSet {
        let class_key = self.class_key(class);
        let class_key = self.resolve_class_like_word(class_key).unwrap_or(class_key);
        let mut all_descendants = WordSet::default();
        let mut queue = vec![&class_key];
        let mut visited = WordSet::default();
        visited.insert(class_key);

        while let Some(current_name) = queue.pop() {
            if let Some(direct_descendants) = self.direct_classlike_descendants.get(current_name) {
                for descendant in direct_descendants {
                    if visited.insert(*descendant) {
                        all_descendants.insert(*descendant);
                        queue.push(descendant);
                    }
                }
            }
        }

        all_descendants
    }

    /// Generates the synthetic display name for an anonymous class based on
    /// its declaring file and span. Delegates to [`crate::get_anonymous_class_name`].
    #[must_use]
    pub fn get_anonymous_class_name(file: &File, span: Span) -> Word {
        crate::get_anonymous_class_name(file, span)
    }

    /// Retrieves the metadata for an anonymous class based on its declaring
    /// file and span.
    #[must_use]
    pub fn get_anonymous_class(&self, file: &File, span: Span) -> Option<&ClassLikeMetadata> {
        let name = Self::get_anonymous_class_name(file, span);
        self.get_class_like(name)
    }

    /// Gets the file signature for a given file ID.
    ///
    /// # Arguments
    ///
    /// * `file_id` - The file identifier
    ///
    /// # Returns
    ///
    /// A reference to the `FileSignature` if it exists, or `None` if the file has no signature.
    #[inline]
    #[must_use]
    pub fn get_file_signature(&self, file_id: &FileId) -> Option<&FileSignature> {
        self.file_signatures.get(file_id).map(|signature| &**signature)
    }

    /// Adds or updates a file signature for a given file ID.
    ///
    /// # Arguments
    ///
    /// * `file_id` - The file identifier
    /// * `signature` - The file signature
    ///
    /// # Returns
    ///
    /// The previous `FileSignature` if it existed.
    #[inline]
    pub fn set_file_signature(&mut self, file_id: FileId, signature: FileSignature) -> Option<FileSignature> {
        self.file_signatures.insert(file_id, Shared::new(signature)).map(Shared::into_inner)
    }

    /// Marks safe symbols based on diff and invalidation cascade.
    ///
    /// After this function runs, `self.safe_symbols` and `self.safe_symbol_members`
    /// will contain all symbols that can be safely skipped during analysis.
    ///
    /// # Arguments
    ///
    /// * `diff` - The computed diff between old and new code
    /// * `references` - Symbol reference graph from previous run
    ///
    /// # Returns
    /// Returns the logical names of files whose top-level code references an invalidated symbol.
    pub fn mark_safe_symbols(
        &mut self,
        diff: &CodebaseDiff,
        references: &SymbolReferences,
    ) -> (WordSet, HashSet<SymbolIdentifier>) {
        let (invalid_symbols, partially_invalid, invalid_files) = references.get_invalid_symbols(self, diff);

        // Mark all symbols in 'keep' set as safe (unless invalidated by cascade)
        for keep_symbol in diff.get_keep() {
            if !invalid_symbols.contains(keep_symbol) {
                if keep_symbol.1.is_empty() {
                    // Top-level symbol (class, function, constant)
                    if !partially_invalid.contains(&keep_symbol.0) {
                        self.safe_symbols.insert(keep_symbol.0);
                    }
                } else {
                    // Member (method, property, class constant)
                    self.safe_symbol_members.insert(*keep_symbol);
                }
            }
        }

        let mut invalid_symbols = invalid_symbols;
        invalid_symbols.extend(partially_invalid.into_iter().map(|name| (name, empty_word())));

        (invalid_files, invalid_symbols)
    }

    /// Drops each PHP# module whose name a plain PHP class holds in any case, with its members, as [`Self::extend`]
    /// drops a module that shares its key with a plain PHP class, spec section 32: the module keys its exact name and
    /// the class its lowercase name, spec section 24, and plain PHP finds the class in any case. The module's file then
    /// reports it as a duplicate.
    /// The modules are the ones the rows hold and the class-likes written since the rows were made, which have none yet.
    pub(crate) fn drop_modules_named_like_plain_classes(&mut self) {
        let modules: Vec<Word> = self
            .class_like_rows
            .iter()
            .filter(|(_, row)| row.flags.is_module())
            .map(|(key, _)| *key)
            .chain(self.written_class_likes.iter().copied())
            .collect::<WordSet>()
            .into_iter()
            .filter(|key| {
                let lowercase = ascii_lowercase_word(key.as_bytes());
                lowercase != *key
                    && self.class_likes.get(key).is_some_and(|metadata| metadata.flags.is_module())
                    && self.class_likes.get(&lowercase).is_some_and(|plain| !plain.flags.is_sharp())
            })
            .collect();

        for module in modules {
            let methods: Vec<(Word, Word)> =
                self.function_likes.keys().filter(|(class, _)| *class == module).copied().collect();
            for method in methods {
                self.function_likes.remove(&method);
                self.written_function_likes.insert(method);
            }
            self.class_likes.remove(&module);
            self.symbols.remove(module);
            self.written_class_likes.insert(module);
        }
    }

    /// Merges information from another `CodebaseMetadata` into this one.
    ///
    /// When both metadata have the same priority, the one whose file's name sorts first is kept, as
    /// [`should_replace_metadata`] decides, for the same result whatever order the files are scanned in.
    pub fn extend(&mut self, other: CodebaseMetadata) {
        self.written_class_likes.extend(other.class_likes.keys().copied());
        self.written_function_likes.extend(other.function_likes.keys().copied());
        self.file_names.extend(other.file_names);
        self.standard_library_files.extend(other.standard_library_files);
        self.uses_only_files.extend(other.uses_only_files);
        let class_likes_changed = !other.class_likes.is_empty();
        for (k, mut v) in other.class_likes {
            match self.class_likes.entry(k) {
                Entry::Occupied(mut entry) => {
                    if should_replace_metadata(
                        &self.file_names,
                        &self.standard_library_files,
                        (entry.get().flags, entry.get().span),
                        (v.flags, v.span),
                    ) {
                        v.version_constraint.merge(entry.get().version_constraint.clone());
                        entry.insert(v);
                    } else {
                        entry.get_mut().version_constraint.merge(v.version_constraint.clone());
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }

        if class_likes_changed && !self.class_like_alias_declarations.is_empty() {
            self.class_like_aliases_dirty = true;
        }

        self.merge_class_like_alias_declarations(other.class_like_alias_declarations);

        for (k, mut v) in other.function_likes {
            match self.function_likes.entry(k) {
                Entry::Occupied(mut entry) => {
                    if should_replace_metadata(
                        &self.file_names,
                        &self.standard_library_files,
                        (entry.get().flags, entry.get().span),
                        (v.flags, v.span),
                    ) {
                        v.version_constraint.merge(entry.get().version_constraint.clone());
                        entry.insert(v);
                    } else {
                        entry.get_mut().version_constraint.merge(v.version_constraint.clone());
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }

        for (k, mut v) in other.constants {
            match self.constants.entry(k) {
                Entry::Occupied(mut entry) => {
                    if should_replace_metadata(
                        &self.file_names,
                        &self.standard_library_files,
                        (entry.get().flags, entry.get().span),
                        (v.flags, v.span),
                    ) {
                        v.version_constraint.merge(entry.get().version_constraint.clone());
                        entry.insert(v);
                    } else {
                        entry.get_mut().version_constraint.merge(v.version_constraint.clone());
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }

        self.symbols.extend(other.symbols.into_inner());
        self.merge_externs(other.externs);
        self.merge_modules(other.modules);
        self.merge_extern_namespaces(other.extern_namespaces);
        self.merge_namespace_imports(other.namespace_imports);
        self.merge_extensions(other.extensions);

        for (k, v) in other.all_class_like_descendants {
            self.all_class_like_descendants.entry(k).or_default().extend(v);
        }

        for (k, v) in other.direct_classlike_descendants {
            self.direct_classlike_descendants.entry(k).or_default().extend(v);
        }

        self.file_signatures.extend(other.file_signatures);
        self.test_files.extend(other.test_files);
        self.application_files.extend(other.application_files);
        self.dev_packages.extend(other.dev_packages);
        self.safe_symbols.extend(other.safe_symbols);
        self.safe_symbol_members.extend(other.safe_symbol_members);
        self.infer_types_from_usage |= other.infer_types_from_usage;
        self.merge_patch_class_likes(other.patch_class_likes);
        self.merge_patch_function_likes(other.patch_function_likes);
        self.merge_patch_constants(other.patch_constants);
    }

    /// Extends this codebase with another by reference, cloning only individual entries.
    ///
    /// This is more efficient than `extend(other.clone())` because it avoids allocating
    /// a full clone of the source metadata's outer HashMap/WordMap structures. Only
    /// individual entries that need insertion are cloned.
    pub fn extend_ref(&mut self, other: &CodebaseMetadata) {
        self.written_class_likes.extend(other.class_likes.keys().copied());
        self.written_function_likes.extend(other.function_likes.keys().copied());
        self.file_names.extend(other.file_names.iter().map(|(file, name)| (*file, *name)));
        let class_likes_changed = !other.class_likes.is_empty();
        for (k, v) in &other.class_likes {
            match self.class_likes.entry(*k) {
                Entry::Occupied(mut entry) => {
                    if should_replace_metadata(
                        &self.file_names,
                        &self.standard_library_files,
                        (entry.get().flags, entry.get().span),
                        (v.flags, v.span),
                    ) {
                        let mut new = v.clone();
                        new.version_constraint.merge(entry.get().version_constraint.clone());
                        entry.insert(new);
                    } else {
                        entry.get_mut().version_constraint.merge(v.version_constraint.clone());
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v.clone());
                }
            }
        }

        if class_likes_changed && !self.class_like_alias_declarations.is_empty() {
            self.class_like_aliases_dirty = true;
        }

        self.merge_class_like_alias_declarations(
            other.class_like_alias_declarations.iter().map(|(alias, declaration)| (*alias, *declaration)),
        );

        for (k, v) in &other.function_likes {
            match self.function_likes.entry(*k) {
                Entry::Occupied(mut entry) => {
                    if should_replace_metadata(
                        &self.file_names,
                        &self.standard_library_files,
                        (entry.get().flags, entry.get().span),
                        (v.flags, v.span),
                    ) {
                        let mut new = v.clone();
                        new.version_constraint.merge(entry.get().version_constraint.clone());
                        entry.insert(new);
                    } else {
                        entry.get_mut().version_constraint.merge(v.version_constraint.clone());
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v.clone());
                }
            }
        }

        for (k, v) in &other.constants {
            match self.constants.entry(*k) {
                Entry::Occupied(mut entry) => {
                    if should_replace_metadata(
                        &self.file_names,
                        &self.standard_library_files,
                        (entry.get().flags, entry.get().span),
                        (v.flags, v.span),
                    ) {
                        let mut new = v.clone();
                        new.version_constraint.merge(entry.get().version_constraint.clone());
                        entry.insert(new);
                    } else {
                        entry.get_mut().version_constraint.merge(v.version_constraint.clone());
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v.clone());
                }
            }
        }

        self.symbols.extend_ref(&other.symbols);
        self.merge_externs(other.externs.iter().map(|(target, declarations)| (*target, declarations.clone())));
        self.merge_modules(other.modules.iter().cloned());
        self.merge_extern_namespaces(other.extern_namespaces.iter().copied());
        self.merge_namespace_imports(other.namespace_imports.iter().copied());
        self.merge_extensions(other.extensions.iter().map(|(name, members)| (*name, members.clone())));

        for (k, v) in &other.all_class_like_descendants {
            self.all_class_like_descendants.entry(*k).or_default().extend(v.iter().copied());
        }

        for (k, v) in &other.direct_classlike_descendants {
            self.direct_classlike_descendants.entry(*k).or_default().extend(v.iter().copied());
        }

        for (k, v) in &other.file_signatures {
            self.file_signatures.insert(*k, v.clone());
        }
        self.standard_library_files.extend(other.standard_library_files.iter().copied());
        self.uses_only_files.extend(other.uses_only_files.iter().copied());
        self.test_files.extend(other.test_files.iter().copied());
        self.application_files.extend(other.application_files.iter().copied());
        self.dev_packages.extend(other.dev_packages.iter().map(|(file, packages)| (*file, packages.clone())));
        self.safe_symbols.extend(other.safe_symbols.iter().copied());
        self.safe_symbol_members.extend(other.safe_symbol_members.iter().copied());
        self.infer_types_from_usage |= other.infer_types_from_usage;
        self.merge_patch_class_likes(other.patch_class_likes.iter().map(|(k, v)| (*k, v.clone())));
        self.merge_patch_function_likes(other.patch_function_likes.iter().map(|(k, v)| (*k, v.clone())));
        self.merge_patch_constants(other.patch_constants.iter().map(|(k, v)| (*k, v.clone())));
    }

    fn merge_class_like_alias_declarations(
        &mut self,
        declarations: impl IntoIterator<Item = (Word, (Word, Span, MetadataFlags))>,
    ) {
        for (alias, (target, span, flags)) in declarations {
            self.add_class_like_alias(alias, target, span, flags);
        }
    }

    /// Adds another codebase's `extern` declarations, keeping each target's declarations in the order
    /// [`ExternMetadata`] sorts them, whatever order the files merge in.
    fn merge_externs(&mut self, incoming: impl IntoIterator<Item = ((Word, Word), Vec<ExternMetadata>)>) {
        for (target, declarations) in incoming {
            let merged = self.externs.entry(target).or_default();
            merged.extend(declarations);
            merged.sort_unstable();
            merged.dedup();
        }
    }

    /// Gives each class, method and function an `extern` line declares the attributes written before the line, as its
    /// own, spec section 29. A declaration keeps one it holds already, and [`Self::remove_entries_by_keys`] takes away
    /// those of a file that goes.
    pub(crate) fn apply_extern_attributes(&mut self) {
        let lines: Vec<((Word, Word), Vec<AttributeMetadata>)> = self
            .externs
            .values()
            .flatten()
            .filter(|declaration| !declaration.attributes.is_empty())
            .filter_map(|declaration| Some((self.extern_declaration(declaration)?, declaration.attributes.clone())))
            .collect();
        self.extern_attribute_targets.clear();
        for ((class, member), added) in lines {
            for attribute in &added {
                let targets = self.extern_attribute_targets.entry(attribute.span.file_id).or_default();
                if !targets.contains(&(class, member)) {
                    targets.push((class, member));
                }
            }
            let attributes = if member.is_empty() {
                self.class_likes.get_mut(&class).map(|class_like| &mut class_like.attributes)
            } else {
                self.function_likes.get_mut(&(class, member)).map(|function_like| &mut function_like.attributes)
            };
            let Some(attributes) = attributes else {
                continue;
            };
            let mut joined = false;
            for attribute in &added {
                if !attributes.contains(attribute) {
                    attributes.push(attribute.clone());
                    joined = true;
                }
            }
            if joined {
                if member.is_empty() {
                    self.written_class_likes.insert(class);
                } else {
                    self.written_function_likes.insert((class, member));
                }
            }
        }
    }

    /// Adds another codebase's modules, keeping them in the order [`ModuleMetadata`] sorts them, whatever order the
    /// files merge in.
    fn merge_modules(&mut self, incoming: impl IntoIterator<Item = ModuleMetadata>) {
        self.modules.extend(incoming);
        self.modules.sort_by_key(|module| (module.file, module.span.start.offset));
        self.modules.dedup();
    }

    /// Adds another codebase's `extern namespace` declarations, keeping them sorted, whatever order the files merge in.
    fn merge_namespace_imports(&mut self, incoming: impl IntoIterator<Item = NamespaceImportMetadata>) {
        merge_sorted(&mut self.namespace_imports, incoming);
    }

    fn merge_extern_namespaces(&mut self, incoming: impl IntoIterator<Item = ExternNamespaceMetadata>) {
        merge_sorted(&mut self.extern_namespaces, incoming);
    }

    /// Adds another codebase's extension members, keeping each name's members in span order, whatever order the files
    /// merge in.
    fn merge_extensions(&mut self, incoming: impl IntoIterator<Item = (Word, Vec<(Span, MethodIdentifier)>)>) {
        for (name, members) in incoming {
            let merged = self.extensions.entry(name).or_default();
            merged.extend(members);
            merged.sort_unstable();
            merged.dedup();
        }
    }

    /// Merges patch class-likes from another codebase, diagnosing collisions.
    ///
    /// At most one patch may target a given symbol. When two patches collide, the first-merged
    /// entry is kept and a [`PatchDuplicateTarget`](ScanningIssueKind::PatchDuplicateTarget)
    /// diagnostic referencing both sites is attached to it, rather than letting one silently
    /// overwrite the other in hash-order.
    fn merge_patch_class_likes(&mut self, incoming: impl IntoIterator<Item = (Word, ClassLikeMetadata)>) {
        for (k, v) in incoming {
            match self.patch_class_likes.entry(k) {
                Entry::Occupied(mut entry) => {
                    let diagnostic = duplicate_patch_class_diagnostic(entry.get(), &v);
                    entry.get_mut().issues.push(diagnostic);
                }
                Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }
    }

    /// Merges patch function-likes from another codebase, diagnosing collisions on free
    /// functions. Method collisions are subsumed by the enclosing class's duplicate
    /// diagnostic, so only keys with an empty class component are reported here.
    fn merge_patch_function_likes(&mut self, incoming: impl IntoIterator<Item = ((Word, Word), FunctionLikeMetadata)>) {
        for (k, v) in incoming {
            match self.patch_function_likes.entry(k) {
                Entry::Occupied(mut entry) => {
                    if k.0.is_empty() {
                        let diagnostic = duplicate_patch_function_diagnostic(entry.get(), &v);
                        entry.get_mut().issues.push(diagnostic);
                    }
                }
                Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }
    }

    /// Merges patch constants from another codebase, diagnosing collisions.
    fn merge_patch_constants(&mut self, incoming: impl IntoIterator<Item = (Word, ConstantMetadata)>) {
        for (k, v) in incoming {
            match self.patch_constants.entry(k) {
                Entry::Occupied(mut entry) => {
                    let diagnostic = duplicate_patch_constant_diagnostic(entry.get(), &v);
                    entry.get_mut().issues.push(diagnostic);
                }
                Entry::Vacant(entry) => {
                    entry.insert(v);
                }
            }
        }
    }

    /// Moves every scanned entry of this per-file partial into the patch maps.
    ///
    /// Called on a per-file partial right after `scan_program` when the file is a
    /// [`FileType::Patch`]. Symbols and descendants from a patch partial are dropped — the
    /// FQCN belongs to whichever non-patch source originally declared it (or it's an orphan
    /// which `apply_patches_pass` will diagnose later).
    pub fn convert_partial_to_patch(&mut self) {
        for (k, v) in std::mem::take(&mut self.class_likes) {
            self.patch_class_likes.insert(k, v.into_inner());
        }

        for (k, v) in std::mem::take(&mut self.function_likes) {
            self.patch_function_likes.insert(k, v.into_inner());
        }

        for (k, v) in std::mem::take(&mut self.constants) {
            self.patch_constants.insert(k, v.into_inner());
        }

        self.symbols = Shared::default();
        self.class_like_aliases.clear();
        self.class_like_alias_declarations.clear();
        self.class_like_aliases_dirty = false;
        self.all_class_like_descendants.clear();
        self.direct_classlike_descendants.clear();
    }

    /// Folds every entry in the `patch_*` maps into the matching vendor / built-in entry,
    /// attaching validation diagnostics to the patch entry's `issues` list.
    ///
    /// At most one patch may target a given symbol, so each entry is applied directly to its
    /// target. A patch whose target is user-defined is inert (user definitions win); a patch
    /// with no matching target is diagnosed as an orphan.
    ///
    /// Must be called after all partials have been merged so the slots patches target are
    /// present.
    pub fn apply_patches_pass(&mut self) {
        // `(class, method)` slots where a patch overrides a method inherited from an ancestor.
        // No function-like exists at these keys yet, so the function loop below materializes
        // them from the patch's own scanned declaration rather than treating them as orphans.
        let mut inherited_overrides: HashSet<(Word, Word)> = HashSet::default();

        let class_keys: Vec<Word> = self.patch_class_likes.keys().copied().collect();
        for fqcn in class_keys {
            let Some(target) = self.class_likes.get(&fqcn) else {
                if let Some(p) = self.patch_class_likes.get_mut(&fqcn) {
                    let diag = orphan_patch_class_diagnostic(p);
                    p.issues.push(diag);
                }
                continue;
            };
            // User-defined targets win; the patch entry is inert. Leave any scan-time issues
            // on it intact — they still belong to the patch source.
            if target.flags.is_user_defined() {
                continue;
            }

            let mut working = target.clone();
            let inherited = collect_inherited_patch_methods(
                &working,
                &self.patch_class_likes[&fqcn],
                &self.class_likes,
                &self.symbols,
            );
            inherited_overrides.extend(inherited.iter().map(|method| (fqcn, *method)));
            if let Some(patch_entry) = self.patch_class_likes.get_mut(&fqcn) {
                working.apply_patch(patch_entry, &inherited);
            }
            self.class_likes.insert(fqcn, working);
            self.written_class_likes.insert(fqcn);
        }

        let func_keys: Vec<(Word, Word)> = self.patch_function_likes.keys().copied().collect();
        for key in func_keys {
            let Some(target) = self.function_likes.get(&key) else {
                if inherited_overrides.contains(&key) {
                    // The patch overrides a method inherited from an ancestor, so no slot exists
                    // at `(class, method)` yet. The patch file declares the method in full, so
                    // promote its scanned function-like as this class's own declaration; the
                    // class loop has already pointed the declaring/appearing ids at this slot.
                    if let Some(p) = self.patch_function_likes.get(&key) {
                        let materialized = p.clone();
                        self.function_likes.insert(key, materialized.into());
                        self.written_function_likes.insert(key);
                    }
                    continue;
                }
                // Methods of an orphan patch class are covered by the class-level diagnostic;
                // only free functions need their own orphan diagnostic.
                if key.0.is_empty()
                    && let Some(p) = self.patch_function_likes.get_mut(&key)
                {
                    let diag = orphan_patch_function_diagnostic(p);
                    p.issues.push(diag);
                }
                continue;
            };
            if target.flags.is_user_defined() {
                continue;
            }

            let mut working = target.clone();
            if let Some(patch_entry) = self.patch_function_likes.get_mut(&key) {
                working.apply_patch(patch_entry);
            }
            self.function_likes.insert(key, working);
            self.written_function_likes.insert(key);
        }

        let const_keys: Vec<Word> = self.patch_constants.keys().copied().collect();
        for fqcn in const_keys {
            let Some(target) = self.constants.get(&fqcn) else {
                if let Some(p) = self.patch_constants.get_mut(&fqcn) {
                    let diag = orphan_patch_constant_diagnostic(p);
                    p.issues.push(diag);
                }
                continue;
            };
            if target.flags.is_user_defined() {
                continue;
            }

            let mut working = target.clone();
            if let Some(patch_entry) = self.patch_constants.get(&fqcn) {
                working.apply_patch(patch_entry);
            }
            self.constants.insert(fqcn, working);
        }
    }

    /// Extracts only the keys that this per-file metadata currently "owns" in the given
    /// merged codebase; i.e. keys whose span in `merged` matches this metadata's span.
    ///
    /// This is what you want for incremental fingerprints. [`extract_keys`](Self::extract_keys)
    /// captures *every* key the scan produced, including ones that lost the tiebreak in
    /// [`extend`](Self::extend) / [`extend_ref`](Self::extend_ref) when another file defined
    /// the same FQN. Using `extract_keys` as a removal fingerprint then causes a nasty
    /// cross-file bug: touching file *B* can remove an entry that file *A* actually owns,
    /// because [`remove_entries_by_keys`](Self::remove_entries_by_keys) deletes by FQN
    /// without checking who the current owner is. The analyzer then reports a spurious
    /// "duplicate definition" when it walks *A* and finds *B*'s span in the codebase.
    ///
    /// By only recording the keys whose spans still match *this* metadata, removing the
    /// fingerprint later becomes a safe no-op when another file won the merge. The
    /// removal only drops the entries this file genuinely put into the merged codebase.
    #[must_use]
    pub fn extract_owned_keys(&self, merged: &CodebaseMetadata) -> CodebaseEntryKeys {
        let class_like_names = self
            .class_likes
            .iter()
            .filter(|(name, meta)| merged.class_likes.get(*name).is_some_and(|m| m.span == meta.span))
            .map(|(name, _)| *name)
            .collect();

        let class_like_aliases = self
            .class_like_alias_declarations
            .iter()
            .filter(|(name, (_, span, _))| {
                merged.class_like_alias_declarations.get(*name).is_some_and(|(_, merged_span, _)| merged_span == span)
            })
            .map(|(alias, (target, span, _))| (*alias, *target, *span))
            .collect();

        let function_like_keys = self
            .function_likes
            .iter()
            .filter(|(key, meta)| merged.function_likes.get(key).is_some_and(|m| m.span == meta.span))
            .map(|(key, _)| *key)
            .collect();

        let constant_names = self
            .constants
            .iter()
            .filter(|(name, meta)| merged.constants.get(*name).is_some_and(|m| m.span == meta.span))
            .map(|(name, _)| *name)
            .collect();

        // A file signature and a folder are always owned by their file (there is at most one of each per file).
        let mut file_ids: Vec<FileId> = self.file_signatures.keys().chain(self.file_names.keys()).copied().collect();
        file_ids.sort_unstable();
        file_ids.dedup();

        CodebaseEntryKeys {
            class_like_names,
            class_like_aliases,
            modules: self.modules.clone(),
            function_like_keys,
            constant_names,
            file_ids,
        }
    }

    /// Removes entries whose keys match the given [`CodebaseEntryKeys`].
    ///
    /// This is the lightweight equivalent of [`remove_entries_of()`] — it performs the
    /// same removals but from a compact key set instead of a full `CodebaseMetadata` reference.
    pub fn remove_entries_by_keys(&mut self, keys: &CodebaseEntryKeys) {
        if !keys.class_like_names.is_empty() && !self.class_like_alias_declarations.is_empty() {
            self.class_like_aliases_dirty = true;
        }

        self.written_class_likes.extend(keys.class_like_names.iter().copied());
        self.written_function_likes.extend(keys.function_like_keys.iter().copied());
        for k in &keys.class_like_names {
            self.class_likes.remove(k);
            self.scanned_class_likes.remove(k);
            self.symbols.remove(*k);
        }

        for (alias, _, _) in &keys.class_like_aliases {
            self.class_like_alias_declarations.remove(alias);
            self.class_like_aliases_dirty = true;
        }

        for k in &keys.function_like_keys {
            self.function_likes.remove(k);
        }

        for k in &keys.constant_names {
            self.constants.remove(k);
        }

        for k in &keys.file_ids {
            self.file_signatures.remove(k);
            self.file_names.remove(k);
            self.standard_library_files.remove(k);
            self.uses_only_files.remove(k);
            self.test_files.remove(k);
            self.application_files.remove(k);
            self.dev_packages.remove(k);
        }

        // Drop any patch entry that originated from a file signature we just removed; a patch
        // entry's originating file is recorded on its span.
        let removed_files: HashSet<FileId> = keys.file_ids.iter().copied().collect();
        self.patch_class_likes.retain(|_, m| !removed_files.contains(&m.span.file_id));
        self.patch_function_likes.retain(|_, m| !removed_files.contains(&m.span.file_id));
        self.patch_constants.retain(|_, m| !removed_files.contains(&m.span.file_id));
        let goes = |declaration: &ExternMetadata| removed_files.contains(&declaration.span.file_id);
        if self.externs.values().flatten().any(goes) {
            for declarations in self.externs.values_mut() {
                declarations.retain(|declaration| !goes(declaration));
            }
            self.externs.retain(|_, declarations| !declarations.is_empty());
        }
        // An `extern` line of a file that goes takes its attributes away from what it declares. An entry that holds none of
        // them stays as it is, so no copy of the codebase copies an entry it shares.
        let removed = |attribute: &AttributeMetadata| removed_files.contains(&attribute.span.file_id);
        let targets: Vec<(Word, Word)> =
            keys.file_ids.iter().filter_map(|file| self.extern_attribute_targets.remove(file)).flatten().collect();
        for (class, member) in targets {
            let attributes = if member.is_empty() {
                self.class_likes
                    .get_mut(&class)
                    .filter(|class_like| class_like.attributes.iter().any(removed))
                    .map(|class_like| &mut class_like.attributes)
            } else {
                self.function_likes
                    .get_mut(&(class, member))
                    .filter(|function_like| function_like.attributes.iter().any(removed))
                    .map(|function_like| &mut function_like.attributes)
            };
            if let Some(attributes) = attributes {
                attributes.retain(|attribute| !removed(attribute));
                if member.is_empty() {
                    self.written_class_likes.insert(class);
                } else {
                    self.written_function_likes.insert((class, member));
                }
            }
        }
        self.modules.retain(|module| !removed_files.contains(&module.span.file_id));
        self.extern_namespaces.retain(|declaration| !removed_files.contains(&declaration.span.file_id));
        self.namespace_imports.retain(|import| !removed_files.contains(&import.span.file_id));
        for members in self.extensions.values_mut() {
            members.retain(|(span, _)| !removed_files.contains(&span.file_id));
        }
        self.extensions.retain(|_, members| !members.is_empty());
    }

    /// The class-likes, their scans and the function-likes each file of `owners`, each file's keys in order, owns, as
    /// [`CodebaseParts::part`] gives them, each the copy this codebase holds, then those no file owns. An entry the keys of
    /// two files name belongs to the first.
    #[must_use]
    pub fn file_entries(&self, owners: &[&CodebaseEntryKeys]) -> Vec<CodebaseEntries> {
        let empty = || CodebaseEntries {
            class_likes: WordMap::default(),
            scanned_class_likes: WordMap::default(),
            function_likes: crate::member_reads::FunctionLikes::default(),
        };
        let mut named: HashSet<Word> = HashSet::default();
        let mut named_functions: HashSet<(Word, Word)> = HashSet::default();
        let mut all = Vec::with_capacity(owners.len() + 1);
        for keys in owners {
            let mut entries = empty();
            for name in &keys.class_like_names {
                if !named.insert(*name) {
                    continue;
                }
                if let Some(class_like) = self.class_likes.get(name) {
                    entries.class_likes.insert(*name, Shared::clone(class_like));
                }
                if let Some(class_like) = self.scanned_class_likes.get(name) {
                    entries.scanned_class_likes.insert(*name, Shared::clone(class_like));
                }
            }
            for key in &keys.function_like_keys {
                if named_functions.insert(*key)
                    && let Some(function_like) = self.function_likes.get(key)
                {
                    entries.function_likes.insert(*key, Shared::clone(function_like));
                }
            }
            all.push(entries);
        }
        let mut left = empty();
        for (name, class_like) in self.class_likes.iter().filter(|(name, _)| !named.contains(*name)) {
            left.class_likes.insert(*name, Shared::clone(class_like));
        }
        for (name, class_like) in self.scanned_class_likes.iter().filter(|(name, _)| !named.contains(*name)) {
            left.scanned_class_likes.insert(*name, Shared::clone(class_like));
        }
        for (key, function_like) in self.function_likes.iter().filter(|(key, _)| !named_functions.contains(*key)) {
            left.function_likes.insert(*key, Shared::clone(function_like));
        }
        all.push(left);

        all
    }

    /// The parts of this codebase for `owners`, each file's keys in order, one for each file and one for the rest, as
    /// [`CodebaseParts::part`] gives them. An entry the keys of two files name belongs to the first, and what a file's
    /// code declares to the last of the files that list it.
    #[must_use]
    pub fn parts<'codebase>(&'codebase self, owners: &[&'codebase CodebaseEntryKeys]) -> CodebaseParts<'codebase> {
        let mut parts = CodebaseParts {
            codebase: self,
            owners: owners.to_vec(),
            class_likes: WordMap::default(),
            aliases: WordMap::default(),
            function_likes: HashMap::default(),
            files: HashMap::default(),
            declared: std::iter::repeat_with(Declared::default).take(owners.len() + 1).collect(),
        };
        let mut last: HashMap<FileId, usize> = HashMap::default();
        for (index, keys) in owners.iter().enumerate() {
            for name in &keys.class_like_names {
                parts.class_likes.entry(*name).or_insert(index);
            }
            for (alias, _, _) in &keys.class_like_aliases {
                parts.aliases.entry(*alias).or_insert(index);
            }
            for key in &keys.function_like_keys {
                parts.function_likes.entry(*key).or_insert(index);
            }
            for file in &keys.file_ids {
                parts.files.entry(*file).or_insert(index);
                last.insert(*file, index);
            }
        }
        let owner = |span: &Span| last.get(&span.file_id).copied().unwrap_or(owners.len());
        let declared = &mut parts.declared;
        for (name, patch) in &self.patch_class_likes {
            declared[owner(&patch.span)].patch_class_likes.push((*name, patch));
        }
        for (key, patch) in &self.patch_function_likes {
            declared[owner(&patch.span)].patch_function_likes.push((*key, patch));
        }
        for (name, patch) in &self.patch_constants {
            declared[owner(&patch.span)].patch_constants.push((*name, patch));
        }
        for (target, declarations) in &self.externs {
            for declaration in declarations {
                declared[owner(&declaration.span)].externs.push((*target, declaration));
            }
        }
        for module in &self.modules {
            declared[owner(&module.span)].modules.push(module);
        }
        for declaration in &self.extern_namespaces {
            declared[owner(&declaration.span)].extern_namespaces.push(declaration);
        }
        for import in &self.namespace_imports {
            declared[owner(&import.span)].namespace_imports.push(import);
        }
        for (name, members) in &self.extensions {
            for member in members {
                declared[owner(&member.0)].extensions.push((*name, member));
            }
        }

        parts
    }

    /// Moves the class-likes, their scans and the function-likes out of this codebase into a part of their own, the
    /// entries each copy of a codebase shares, which [`Self::join`] puts back.
    #[must_use]
    pub fn split_off_shared_entries(&mut self) -> CodebaseMetadata {
        CodebaseMetadata {
            class_likes: std::mem::take(&mut self.class_likes),
            scanned_class_likes: std::mem::take(&mut self.scanned_class_likes),
            function_likes: std::mem::take(&mut self.function_likes),
            ..CodebaseMetadata::default()
        }
    }

    /// Removes each class-like, scan and function-like that is the entry `entries` holds under its key, so what stays is
    /// what a write changed since `entries` were cloned from a codebase.
    pub fn remove_entries_shared_with(&mut self, entries: &CodebaseEntries) {
        self.class_likes.retain(|name, entry| entries.class_likes.get(name) != Some(entry));
        self.scanned_class_likes.retain(|name, entry| entries.scanned_class_likes.get(name) != Some(entry));
        self.function_likes.retain(|key, entry| entries.function_likes.get(key) != Some(entry));
    }

    /// Decodes each stored class-like, function-like and constant now, on every thread, for a caller that reads them all.
    pub fn decode_entries(&self) {
        let class_likes: Vec<&Shared<ClassLikeMetadata>> = self.class_likes.values().collect();
        let function_likes: Vec<&Shared<FunctionLikeMetadata>> = self.function_likes.values().collect();
        let constants: Vec<&Shared<ConstantMetadata>> = self.constants.values().collect();
        rayon::join(
            || class_likes.par_iter().for_each(|entry| entry.decode()),
            || {
                rayon::join(
                    || function_likes.par_iter().for_each(|entry| entry.decode()),
                    || constants.par_iter().for_each(|entry| entry.decode()),
                )
            },
        );
    }

    /// This codebase's class-likes, their scans and function-likes, each shared with this one.
    #[must_use]
    pub fn shared_entries(&self) -> CodebaseEntries {
        CodebaseEntries {
            class_likes: self.class_likes.clone(),
            scanned_class_likes: self.scanned_class_likes.clone(),
            function_likes: self.function_likes.clone(),
        }
    }

    /// This part of a codebase, for [`Self::join`] to put back. A thread that decodes a part takes it apart too, so the
    /// one that joins them all has only entries to move.
    #[must_use]
    pub fn into_joined(mut self: Box<Self>) -> JoinedPart {
        let part = JoinedPart {
            class_likes: std::mem::take(&mut self.class_likes),
            scanned_class_likes: std::mem::take(&mut self.scanned_class_likes),
            function_likes: std::mem::take(&mut self.function_likes).into_map(),
            symbols: std::mem::take(&mut self.symbols).into_inner(),
            file_signatures: std::mem::take(&mut self.file_signatures).into_inner(),
            file_names: std::mem::take(&mut self.file_names),
            standard_library_files: std::mem::take(&mut self.standard_library_files),
            uses_only_files: std::mem::take(&mut self.uses_only_files),
            test_files: std::mem::take(&mut self.test_files),
            application_files: std::mem::take(&mut self.application_files),
            rest: None,
        };
        let holds_more = !self.class_like_alias_declarations.is_empty()
            || !self.externs.is_empty()
            || !self.modules.is_empty()
            || !self.extern_namespaces.is_empty()
            || !self.namespace_imports.is_empty()
            || !self.extensions.is_empty()
            || !self.patch_class_likes.is_empty()
            || !self.patch_function_likes.is_empty()
            || !self.patch_constants.is_empty()
            || !self.dev_packages.is_empty();

        JoinedPart { rest: holds_more.then_some(self), ..part }
    }

    /// Puts `parts` back into this codebase, each a part [`CodebaseParts::part`] gave of a file or
    /// [`Self::split_off_shared_entries`] split off a codebase this one is the rest of, so the codebase is the one they
    /// were taken from.
    pub fn join(&mut self, parts: impl IntoIterator<Item = JoinedPart>) {
        // The maps with an entry for each declaration are filled at once, each by a thread that is free.
        let mut every_class_like = Vec::new();
        let mut every_scanned_class_like = Vec::new();
        let mut every_function_like = Vec::new();
        let mut every_symbol = Vec::new();
        let mut every_signature = Vec::new();
        for part in parts {
            let JoinedPart {
                class_likes,
                scanned_class_likes,
                function_likes,
                symbols,
                file_signatures,
                file_names,
                standard_library_files,
                uses_only_files,
                test_files,
                application_files,
                rest,
            } = part;
            every_class_like.push(class_likes);
            every_scanned_class_like.push(scanned_class_likes);
            every_function_like.push(function_likes);
            every_symbol.push(symbols);
            every_signature.push(file_signatures);
            self.file_names.extend(file_names);
            self.standard_library_files.extend(standard_library_files);
            self.uses_only_files.extend(uses_only_files);
            self.test_files.extend(test_files);
            self.application_files.extend(application_files);
            let Some(rest) = rest else {
                continue;
            };
            let CodebaseMetadata {
                infer_types_from_usage: _,
                class_likes: _,
                short_names: _,
                interop_names: _,
                methods_by_attribute: _,
                class_like_rows: _,
                listener_rows: _,
                conditional_function_likes: _,
                class_like_parents: _,
                written_class_likes: _,
                written_function_likes: _,
                class_like_aliases: _,
                class_like_alias_declarations,
                class_like_aliases_dirty: _,
                function_likes: _,
                symbols: _,
                constants: _,
                externs,
                extern_signatures: _,
                modules,
                extern_namespaces,
                namespace_imports,
                import_cycles: _,
                extensions,
                all_class_like_descendants: _,
                direct_classlike_descendants: _,
                safe_symbols: _,
                safe_symbol_members: _,
                extern_attribute_targets: _,
                file_signatures: _,
                patch_class_likes,
                patch_function_likes,
                patch_constants,
                file_names: _,
                standard_library_files: _,
                uses_only_files: _,
                test_files: _,
                application_files: _,
                dev_packages,
                scanned_class_likes: _,
            } = *rest;
            self.class_like_alias_declarations.extend(class_like_alias_declarations);
            for (target, declarations) in externs {
                let joined = self.externs.entry(target).or_default();
                joined.extend(declarations);
                joined.sort_unstable();
            }
            self.modules.extend(modules);
            self.extern_namespaces.extend(extern_namespaces);
            self.namespace_imports.extend(namespace_imports);
            for (name, members) in extensions {
                self.extensions.entry(name).or_default().extend(members);
            }
            self.patch_class_likes.extend(patch_class_likes);
            self.patch_function_likes.extend(patch_function_likes);
            self.patch_constants.extend(patch_constants);
            self.dev_packages.extend(dev_packages);
        }
        let Self { class_likes, scanned_class_likes, function_likes, symbols, file_signatures, .. } = self;
        rayon::join(
            || every_function_like.into_iter().for_each(|part| fill(function_likes, part)),
            || {
                rayon::join(
                    || every_class_like.into_iter().for_each(|part| fill(class_likes, part)),
                    || {
                        every_scanned_class_like.into_iter().for_each(|part| fill(scanned_class_likes, part));
                        every_symbol.into_iter().for_each(|part| symbols.extend(part));
                        every_signature.into_iter().for_each(|part| fill(file_signatures, part));
                    },
                )
            },
        );
        self.modules.sort_by_key(|module| (module.file, module.span.start.offset));
        self.extern_namespaces.sort_unstable();
        self.namespace_imports.sort_unstable();
        for members in self.extensions.values_mut() {
            members.sort_unstable();
        }
    }

    /// Takes the issues of each entry written since they were last taken, and of each constant and patch.
    pub fn take_issues(&mut self, user_defined: bool) -> IssueCollection {
        let mut issues = IssueCollection::new();

        // Only an entry written since the issues were last taken holds any. An entry without issues is left as it is, so
        // no copy of the codebase copies an entry it shares to take none.
        for name in std::mem::take(&mut self.written_class_likes) {
            let Some(meta) = self.class_likes.get_mut(&name) else {
                continue;
            };
            if (user_defined && !meta.flags.is_user_defined()) || meta.issues.is_empty() {
                continue;
            }
            issues.extend(meta.take_issues());
        }

        for key in std::mem::take(&mut self.written_function_likes) {
            let Some(meta) = self.function_likes.get_mut(&key) else {
                continue;
            };
            if (user_defined && !meta.flags.is_user_defined()) || meta.issues.is_empty() {
                continue;
            }
            issues.extend(meta.take_issues());
        }

        // A stored constant that nothing read yet was stored after its issues were taken, and holds none.
        let constants = self.constants.is_decoded().then(|| self.constants.iter());
        let with_issues: Vec<Word> = constants
            .into_iter()
            .flatten()
            .filter(|(_, constant)| constant.is_decoded())
            .filter(|(_, constant)| !constant.issues.is_empty() && (!user_defined || constant.flags.is_user_defined()))
            .map(|(name, _)| *name)
            .collect();
        for name in with_issues {
            if let Some(constant) = self.constants.get_mut(&name) {
                issues.extend(constant.take_issues());
            }
        }

        // Patches are user-authored, so their issues are always reported regardless of the
        // `user_defined` filter. They live in their own maps and never appear in the regular
        // class_likes/function_likes/constants iteration above.
        for meta in self.patch_class_likes.values_mut() {
            issues.extend(meta.take_issues());
        }

        for meta in self.patch_function_likes.values_mut() {
            issues.extend(meta.take_issues());
        }

        for meta in self.patch_constants.values_mut() {
            issues.extend(meta.take_issues());
        }

        issues
    }

    /// Gets all file IDs that have signatures in this metadata.
    ///
    /// This is a helper method for incremental analysis to iterate over all files.
    #[must_use]
    pub fn get_all_file_ids(&self) -> Vec<FileId> {
        self.file_signatures.keys().copied().collect()
    }
}

/// Puts the entries of `part` into `map`, over those of the same key. The smaller of the two moves, since the prelude's
/// part holds most of a codebase.
fn fill<K, V>(map: &mut mago_word::StableMap<K, V>, part: mago_word::StableMap<K, V>)
where
    K: Eq + std::hash::Hash,
{
    if part.len() <= map.len() {
        map.extend(part);
        return;
    }
    for (key, value) in std::mem::replace(map, part) {
        map.entry(key).or_insert(value);
    }
}

/// The key of the field named `name` whose declaration carries `attributes`, spec section 10, and whether the encoding
/// leaves it out when null: the name `[Key("…")]` gives, or the field's own, and `[Key(omitNull: true)]`'s flag, each
/// read against `codebase`, which gives a constant's value. `Sharp\Key` is a PHP# class-like, keyed by its exact name,
/// spec section 24.
fn field_key<'codebase>(
    codebase: &'codebase CodebaseMetadata,
    attributes: &'codebase [AttributeMetadata],
    name: &'codebase [u8],
) -> (&'codebase [u8], bool) {
    let Some(key) = attributes.iter().find(|attribute| attribute.name.as_bytes() == b"Sharp\\Key") else {
        return (name, false);
    };

    (codebase.attribute_text(key, 0, b"name").unwrap_or(name), codebase.attribute_flag(key, 1, b"omitNull"))
}

/// Whether `method` is static, which its method metadata holds, not its flags.
fn is_static_method(method: &FunctionLikeMetadata) -> bool {
    method.method_metadata.as_ref().is_some_and(|method| method.is_static)
}

/// Returns the subset of methods declared by `patch` that are inherited by `target` from
/// an ancestor but not declared on `target` itself. Used by `apply_patch` on class-like
/// metadata to distinguish patch-declared overrides of inherited methods (allowed) from
/// patch-introduced new methods (disallowed).
fn collect_inherited_patch_methods(
    target: &ClassLikeMetadata,
    patch: &ClassLikeMetadata,
    class_likes: &WordMap<Shared<ClassLikeMetadata>>,
    symbols: &Symbols,
) -> WordSet {
    if patch.methods.is_empty() {
        return WordSet::default();
    }
    let ancestor_methods = class_like::collect_ancestor_methods(target, class_likes, symbols);
    patch.methods.iter().filter(|m| ancestor_methods.contains(*m)).copied().collect()
}

fn duplicate_patch_class_diagnostic(kept: &ClassLikeMetadata, dropped: &ClassLikeMetadata) -> Issue {
    Issue::error(format!(
        "Multiple patches target `{}`; at most one patch may target a given symbol.",
        kept.original_name
    ))
    .with_code(ScanningIssueKind::PatchDuplicateTarget)
    .with_annotation(Annotation::primary(dropped.span).with_message("Duplicate patch for this symbol."))
    .with_annotation(Annotation::secondary(kept.span).with_message("Already patched here."))
    .with_help("Merge the conflicting declarations into a single patch, or remove all but one.")
}

fn duplicate_patch_function_diagnostic(kept: &FunctionLikeMetadata, dropped: &FunctionLikeMetadata) -> Issue {
    Issue::error(format!(
        "Multiple patches target function `{}`; at most one patch may target a given symbol.",
        kept.name
    ))
    .with_code(ScanningIssueKind::PatchDuplicateTarget)
    .with_annotation(Annotation::primary(dropped.span).with_message("Duplicate patch for this function."))
    .with_annotation(Annotation::secondary(kept.span).with_message("Already patched here."))
    .with_help("Merge the conflicting declarations into a single patch, or remove all but one.")
}

fn duplicate_patch_constant_diagnostic(kept: &ConstantMetadata, dropped: &ConstantMetadata) -> Issue {
    Issue::error(format!(
        "Multiple patches target constant `{}`; at most one patch may target a given symbol.",
        kept.name
    ))
    .with_code(ScanningIssueKind::PatchDuplicateTarget)
    .with_annotation(Annotation::primary(dropped.span).with_message("Duplicate patch for this constant."))
    .with_annotation(Annotation::secondary(kept.span).with_message("Already patched here."))
    .with_help("Merge the conflicting declarations into a single patch, or remove all but one.")
}

fn orphan_patch_class_diagnostic(meta: &ClassLikeMetadata) -> Issue {
    Issue::error(format!(
        "Patch declares `{}` but no vendored or built-in definition exists to patch.",
        meta.original_name,
    ))
    .with_code(ScanningIssueKind::PatchIntroducesNewSymbol)
    .with_annotation(Annotation::primary(meta.span))
    .with_help(
        "The patch may be misnamed or out-of-date relative to the vendored or built-in definition; \
         check the symbol name and verify the patch still matches the upstream source.",
    )
}

fn orphan_patch_function_diagnostic(meta: &FunctionLikeMetadata) -> Issue {
    Issue::error(format!(
        "Patch declares function `{}` but no vendored or built-in definition exists to patch.",
        meta.name,
    ))
    .with_code(ScanningIssueKind::PatchIntroducesNewSymbol)
    .with_annotation(Annotation::primary(meta.span))
    .with_help(
        "The patch may be misnamed or out-of-date relative to the vendored or built-in definition; \
         check the function name and verify the patch still matches the upstream source.",
    )
}

fn orphan_patch_constant_diagnostic(meta: &ConstantMetadata) -> Issue {
    Issue::error(format!(
        "Patch declares constant `{}` but no vendored or built-in definition exists to patch.",
        meta.name,
    ))
    .with_code(ScanningIssueKind::PatchIntroducesNewSymbol)
    .with_annotation(Annotation::primary(meta.span))
    .with_help(
        "The patch may be misnamed or out-of-date relative to the vendored or built-in definition; \
         check the constant name and verify the patch still matches the upstream source.",
    )
}

/// The types and attributes of `function_like`'s signature, docblock and assertions, and the effects it `uses`, for
/// [`CodebaseMetadata::named_class_likes`].
fn function_like_types<'metadata>(
    function_like: &'metadata FunctionLikeMetadata,
    names: &mut WordSet,
    unions: &mut Vec<&'metadata TUnion>,
    atomics: &mut Vec<&'metadata TAtomic>,
    attributes: &mut Vec<&'metadata AttributeMetadata>,
) {
    names.extend(&function_like.uses);
    attributes.extend(&function_like.attributes);
    unions.extend(&function_like.listens);
    unions.extend(
        [&function_like.return_type_declaration_metadata, &function_like.return_type_metadata]
            .into_iter()
            .flatten()
            .chain(&function_like.thrown_types)
            .chain(function_like.method_metadata.iter().flat_map(|method| method.where_constraints.values()))
            .map(|metadata| &metadata.type_union),
    );
    for parameter in &function_like.parameters {
        parameter_types(parameter, unions, attributes);
    }
    for template in function_like.template_types.values() {
        template_types(template, unions);
    }
    atomics.extend(
        function_like
            .assertions
            .values()
            .chain(function_like.if_true_assertions.values())
            .chain(function_like.if_false_assertions.values())
            .flatten()
            .filter_map(Assertion::get_type),
    );
}

fn parameter_types<'metadata>(
    parameter: &'metadata FunctionLikeParameterMetadata,
    unions: &mut Vec<&'metadata TUnion>,
    attributes: &mut Vec<&'metadata AttributeMetadata>,
) {
    attributes.extend(&parameter.attributes);
    unions.extend(
        [
            parameter.type_declaration_metadata.as_ref(),
            parameter.type_metadata.as_ref(),
            parameter.out_type.as_deref(),
            parameter.closure_this_type.as_deref(),
            parameter.default_type.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|metadata| &metadata.type_union),
    );
}

fn template_types<'metadata>(template: &'metadata GenericTemplate, unions: &mut Vec<&'metadata TUnion>) {
    unions.push(&template.constraint);
    unions.extend(&template.default);
    unions.extend(template.written_bound.iter().map(|bound| &bound.type_union));
}

/// Adds `incoming` to `sorted`, which stays sorted with no duplicate. One file's entries sort together, so a file's
/// entries land in one gap of the others and move only the entries after them, where sorting the whole on each of the
/// project's files made merging them quadratic.
fn merge_sorted<T>(sorted: &mut Vec<T>, incoming: impl IntoIterator<Item = T>)
where
    T: Ord + Copy,
{
    let mut incoming: Vec<T> = incoming.into_iter().collect();
    let (Some(&first), Some(&last)) = (incoming.iter().min(), incoming.iter().max()) else {
        return;
    };
    let start = sorted.partition_point(|entry| *entry < first);
    if sorted.partition_point(|entry| *entry <= last) == start {
        incoming.sort_unstable();
        incoming.dedup();
        sorted.splice(start..start, incoming);
    } else {
        sorted.extend(incoming);
        sorted.sort_unstable();
        sorted.dedup();
    }
}

/// Determines which metadata value to keep when merging duplicates.
///
/// Priority:
///   1. plain PHP > PHP# module — a PHP# module never changes what plain PHP
///      code means, so a plain PHP class-like of its name keeps the name.
///   2. user-defined > patch > external > built-in > other.
///   3. non-polyfill > polyfill — tools like rector/phpstan/psalm ship
///      skeleton stubs gated by `if (!class_exists('X'))` that should never
///      shadow a concrete definition.
///   4. the declaration whose file's name in `file_names` sorts first, as
///      `app/Shop/Cart.sharp` before `src/Shop/Cart.sharp`, and in one file
///      the earlier one, so the user can tell which file keeps the name. A
///      file `file_names` doesn't name, a built-in's, sorts first, and two of
///      them by their spans.
///
/// Returns `true` if the new value should replace the existing one.
fn should_replace_metadata(
    file_names: &HashMap<FileId, Word>,
    standard_library_files: &HashSet<FileId>,
    (existing_flags, existing_span): (MetadataFlags, Span),
    (new_flags, new_span): (MetadataFlags, Span),
) -> bool {
    // Spec section 23 reserves the standard library's names: a declaration of the library keeps its name over any other
    // file's, which the analysis refuses, so every file resolves the name to the library's code.
    let new_is_library = standard_library_files.contains(&new_span.file_id);
    if new_is_library != standard_library_files.contains(&existing_span.file_id) {
        return new_is_library;
    }

    if new_flags.is_module() && !existing_flags.is_sharp() {
        return false;
    }

    if existing_flags.is_module() && !new_flags.is_sharp() {
        return true;
    }

    // A library's polyfill declares a name only when the engine lacks it, as `if (!function_exists('str_starts_with'))`
    // does, so it never takes the name of one the engine builds in, for its signature, its effects or its file.
    if existing_flags.is_built_in() && new_flags.is_polyfill() {
        return false;
    }
    if new_flags.is_built_in() && existing_flags.is_polyfill() {
        return true;
    }

    let new_is_user_defined = new_flags.is_user_defined();
    let existing_is_user_defined = existing_flags.is_user_defined();

    if new_is_user_defined != existing_is_user_defined {
        return new_is_user_defined;
    }

    let new_is_patch = new_flags.is_patch();
    let existing_is_patch = existing_flags.is_patch();

    if new_is_patch != existing_is_patch {
        return new_is_patch;
    }

    let new_is_external = new_flags.is_external();
    let existing_is_external = existing_flags.is_external();

    if new_is_external != existing_is_external {
        return new_is_external;
    }

    let new_is_built_in = new_flags.is_built_in();
    let existing_is_built_in = existing_flags.is_built_in();

    if new_is_built_in != existing_is_built_in {
        return new_is_built_in;
    }

    let new_is_polyfill = new_flags.is_polyfill();
    let existing_is_polyfill = existing_flags.is_polyfill();

    if new_is_polyfill != existing_is_polyfill {
        return !new_is_polyfill;
    }

    let declared_at = |span: Span| (file_names.get(&span.file_id), span);

    declared_at(new_span) < declared_at(existing_span)
}

/// The lowercase short name of the class-like `name`, the part after its last `\`.
/// The key of the global constant `name` in `constants`: its namespace in lowercase, as PHP finds a namespace in any
/// case, and its own name exact. A name whose namespace is lowercase is its own key, so only another one interns.
fn constant_key(name: Word) -> Word {
    let bytes = name.as_bytes();
    match bytes.iter().rposition(|byte| *byte == b'\\') {
        Some(separator) if bytes[..separator].iter().any(u8::is_ascii_uppercase) => {
            ascii_lowercase_constant_name_word(bytes)
        }
        _ => name,
    }
}

fn short_name_key(name: &[u8]) -> Word {
    ascii_lowercase_word(name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name))
}
