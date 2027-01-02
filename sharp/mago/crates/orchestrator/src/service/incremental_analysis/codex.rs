//! The standard library's codex: what a project's analysis and lowering read of the library, made when PHP# releases
//! it, so no project scans, analyzes or lowers the library's files again.

use std::ops::Range;
use std::sync::Arc;
use std::sync::OnceLock;

use mago_analyzer::effects::Body;
use mago_analyzer::effects::EffectSummary;
use mago_analyzer::effects::LibrarySummaries;
use mago_analyzer::effects::overridden_bodies;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::shared::Shared;
use mago_codex::signature::FileSignature;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_objects::Mapped;
use mago_objects::ObjectId;
use mago_sharp_bridge::InlineForm;
use mago_sharp_bridge::LibraryForms;
use mago_sharp_bridge::unit;
use mago_sharp_lean::Translation;
use mago_sharp_lean::TranslationPlaces;
use mago_word::Word;
use rayon::prelude::*;

use crate::error::OrchestratorError;
use crate::service::incremental_analysis::summaries_blob;

/// The file of the standard library's `.sharp` folder that holds its codex.
pub const LIBRARY_CODEX: &str = "library.codex";

/// What a codex starts with, before the release that wrote it, a newline and the hash of the sources it was compiled
/// from, which no release holds.
const MAGIC: &[u8; 8] = b"SHARPCDX";

type Tables = (Vec<(Body, u32)>, Vec<(Vec<u8>, u32)>, Vec<(Body, Vec<Body>)>);

/// The codex's first section, which every analysis reads whole: the scan, each class-like by its PHP name, the offset of
/// each effect summary by its body and of each inline form by its name in the entries that follow, the library bodies
/// that override each body, and how many bytes the entries take.
type Head = (CodebaseMetadata, Vec<LibraryClass>, Vec<(Body, u32)>, Vec<(Vec<u8>, u32)>, Vec<(Body, Vec<Body>)>, u64);

/// The standard library as one release compiled it.
///
/// It holds the scan of its files, each method's return as the analysis of its body gave it, what each of its bodies
/// does by itself, the inline forms its lowering gave, which a project's lowering inlines, and the Lean translation of
/// each of its files with every declaration a project's law may reach, which a project's laws take as Lean's compiled
/// modules are imported by what a downstream file uses.
///
/// The effect summaries and the inline forms are each encoded alone, in a section of entries after the scan, and
/// [`Self::summary`] and [`Self::form`] decode one when it is first read, as a crate's metadata decodes a value when it
/// is first read. An analysis pays for the library bodies a project reaches, and no more.
///
/// The translations are a last section of its bytes, each of which a law check decodes when
/// its laws reach it.
#[derive(Debug)]
pub struct LibraryCodex {
    pub(crate) metadata: CodebaseMetadata,
    /// Each class-like of `metadata`.
    classes: Vec<LibraryClass>,
    /// The ID of the blob of the effect summaries, which every edit's effects name starts from, so no edit encodes and
    /// hashes the whole library's summaries again.
    pub(crate) summaries: ObjectId,
    /// The ID of the blob of the declarations of each library file, in file order, which every edit's declarations name
    /// starts from, so no edit hashes a library file's declarations again.
    pub(crate) declarations: ObjectId,
    /// The encoded effect summaries and inline forms, each at the offset its table names.
    entries: Section,
    summary_table: Vec<(Body, u32)>,
    summary_index: HashMap<Body, usize>,
    summary_cells: Vec<OnceLock<EffectSummary>>,
    form_table: Vec<(Vec<u8>, u32)>,
    form_index: HashMap<Vec<u8>, usize>,
    form_cells: Vec<OnceLock<InlineForm>>,
    /// Each body with the library bodies that override it, in the order the library's summaries name them.
    overriders: Vec<(Body, Vec<Body>)>,
    overrider_index: HashMap<Body, usize>,
    /// The translations' section as the release wrote it.
    stored: Section,
    /// Where [`Self::relocate`] moved each file the translations name, which [`Self::translations`] applies as it
    /// decodes them.
    moved: HashMap<FileId, (FileId, Vec<u8>)>,
    translations: OnceLock<StoredTranslations>,
}

/// Part of a codex's bytes.
#[derive(Debug, Clone)]
struct Section {
    bytes: Arc<Bytes>,
    range: Range<usize>,
}

#[derive(Debug)]
enum Bytes {
    Owned(Vec<u8>),
    Mapped(Mapped),
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Mapped(bytes) => bytes,
        }
    }
}

impl From<Vec<u8>> for Section {
    fn from(bytes: Vec<u8>) -> Self {
        let range = 0..bytes.len();

        Self { bytes: Arc::new(Bytes::Owned(bytes)), range }
    }
}

impl std::ops::Deref for Section {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[self.range.clone()]
    }
}

/// The translations' section, read on the first call that asks for a translation.
#[derive(Debug, Default)]
struct StoredTranslations {
    places: TranslationPlaces,
    each: Vec<StoredTranslation>,
}

/// One translation: where its bytes are in the section, and what they hold, relocated, once a call asked for it.
#[derive(Debug)]
struct StoredTranslation {
    bytes: Range<usize>,
    decoded: OnceLock<Arc<Translation>>,
}

/// What every compile reads of a class-like of the library.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct LibraryClass {
    name: Word,
    /// The file the release named as its declaring file.
    file_id: FileId,
    is_sharp: bool,
}

/// Why a codex can't be read.
#[derive(Debug, PartialEq, Eq)]
pub enum CodexError {
    /// The bytes are not a codex, or a damaged one.
    Unreadable,
    /// Another release wrote it, named here.
    OtherRelease(String),
}

impl Default for LibraryCodex {
    fn default() -> Self {
        Self::new(CodebaseMetadata::default(), Vec::new(), Vec::new(), Vec::new())
    }
}

impl LibraryCodex {
    /// A codex of the library a release compiled, with the `translations` it made.
    ///
    /// # Panics
    ///
    /// Panics when a summary or a form does not encode, which no field of either can make.
    #[must_use]
    pub fn new(
        metadata: CodebaseMetadata,
        effect_summaries: Vec<EffectSummary>,
        forms: Vec<(Vec<u8>, InlineForm)>,
        translations: Vec<Arc<Translation>>,
    ) -> Self {
        let mut entries = Vec::new();
        let summary_table: Vec<(Body, u32)> =
            effect_summaries.iter().map(|summary| (summary.body(), append(&mut entries, summary))).collect();
        let form_table: Vec<(Vec<u8>, u32)> =
            forms.iter().map(|(name, form)| (name.clone(), append(&mut entries, form))).collect();
        let mut overriders: Vec<(Body, Vec<Body>)> = Vec::new();
        let mut position: HashMap<Body, usize> = HashMap::default();
        for summary in &effect_summaries {
            for overridden in overridden_bodies(&metadata, summary.body()) {
                let at = *position.entry(overridden).or_insert_with(|| {
                    overriders.push((overridden, Vec::new()));
                    overriders.len() - 1
                });
                overriders[at].1.push(summary.body());
            }
        }

        let declarations = declarations_blob(&metadata);

        let classes = metadata
            .class_likes
            .values()
            .map(|class| LibraryClass {
                name: class.original_name,
                file_id: class.span.file_id,
                is_sharp: class.flags.is_sharp(),
            })
            .collect();

        Self::assembled(
            metadata,
            classes,
            ObjectId::of_blob(&summaries_blob(&effect_summaries)),
            declarations,
            Section::from(entries),
            (summary_table, form_table, overriders),
            Section::from(Vec::new()),
            OnceLock::from(StoredTranslations {
                places: TranslationPlaces::of(&translations),
                each: translations
                    .into_iter()
                    .map(|translation| StoredTranslation { bytes: 0..0, decoded: OnceLock::from(translation) })
                    .collect(),
            }),
        )
    }

    /// The codex of the parts a release wrote or `decode` read, with the entries not decoded yet.
    #[allow(clippy::too_many_arguments)]
    fn assembled(
        metadata: CodebaseMetadata,
        classes: Vec<LibraryClass>,
        summaries: ObjectId,
        declarations: ObjectId,
        entries: Section,
        (summary_table, form_table, overriders): Tables,
        stored: Section,
        translations: OnceLock<StoredTranslations>,
    ) -> Self {
        Self {
            metadata,
            classes,
            summaries,
            declarations,
            summary_index: summary_table.iter().enumerate().map(|(slot, (body, _))| (*body, slot)).collect(),
            summary_cells: summary_table.iter().map(|_| OnceLock::new()).collect(),
            form_index: form_table.iter().enumerate().map(|(slot, (name, _))| (name.clone(), slot)).collect(),
            form_cells: form_table.iter().map(|_| OnceLock::new()).collect(),
            overrider_index: overriders.iter().enumerate().map(|(slot, (body, _))| (*body, slot)).collect(),
            summary_table,
            form_table,
            overriders,
            entries,
            stored,
            moved: HashMap::default(),
            translations,
        }
    }

    /// The entry at `offset` of the entries, decoded.
    ///
    /// # Panics
    ///
    /// Panics when the bytes at `offset` are no `T`, which only a codex damaged inside its entries can hold.
    fn entry<T>(&self, offset: u32) -> T
    where
        T: serde::de::DeserializeOwned,
    {
        self.entries
            .get(offset as usize..)
            .and_then(|bytes| bincode::serde::decode_from_slice::<T, _>(bytes, bincode::config::standard()).ok())
            .unwrap_or_else(|| panic!("The library's codex holds a damaged entry at {offset}."))
            .0
    }

    /// Each class-like of the library, by its PHP name, with the file the release named as its declaring file.
    pub fn classes(&self) -> impl Iterator<Item = (Word, FileId)> {
        self.classes.iter().map(|class| (class.name, class.file_id))
    }

    /// Each class-like of the library, by its PHP name, with whether it is PHP#.
    pub(crate) fn declared(&self) -> impl Iterator<Item = (Word, bool)> {
        self.classes.iter().map(|class| (class.name, class.is_sharp))
    }

    /// Keeps `moved`, which names each file the codex's translations name as [`Translation::relocate`] takes it: the
    /// release wrote them where the library's package is the workspace, and a project installs the package in its own
    /// folder. [`Self::translations`] applies it as it decodes them.
    pub fn relocate(&mut self, moved: HashMap<FileId, (FileId, Vec<u8>)>) {
        self.moved = moved;
    }

    /// The effect summary of the library body `body`, decoded on the first call that asks for it.
    #[must_use]
    pub fn summary(&self, body: &Body) -> Option<&EffectSummary> {
        let slot = *self.summary_index.get(body)?;

        Some(self.summary_cells[slot].get_or_init(|| self.entry(self.summary_table[slot].1)))
    }

    /// The inline form named `name`, as the lowering names a method, decoded on the first call that asks for it.
    #[must_use]
    pub fn form(&self, name: &[u8]) -> Option<&InlineForm> {
        Some(self.form_at(*self.form_index.get(name)?))
    }

    fn form_at(&self, slot: usize) -> &InlineForm {
        self.form_cells[slot].get_or_init(|| self.entry(self.form_table[slot].1))
    }

    /// The Lean translation of each library file, decoded and relocated.
    ///
    /// # Errors
    ///
    /// Returns [`CodexError::Unreadable`] when the codex's translations are damaged.
    pub fn translations(&self) -> Result<Vec<Arc<Translation>>, CodexError> {
        let stored = self.stored_translations()?;

        stored.each.par_iter().map(|stored| self.translation(stored)).collect()
    }

    /// The Lean translation of each library file that holds a declaration the laws of `translations` reach, as
    /// [`TranslationPlaces::reached`] finds them, decoding no other.
    ///
    /// # Errors
    ///
    /// Returns [`CodexError::Unreadable`] when the codex's translations are damaged.
    pub fn translations_reached(&self, translations: &[Arc<Translation>]) -> Result<Vec<Arc<Translation>>, CodexError> {
        let stored = self.stored_translations()?;

        stored.places.reached(translations, |places| {
            places.par_iter().map(|place| self.translation(&stored.each[*place as usize])).collect()
        })
    }

    fn stored_translations(&self) -> Result<&StoredTranslations, CodexError> {
        if let Some(translations) = self.translations.get() {
            return Ok(translations);
        }
        let ((places, sizes), read) = bincode::serde::decode_from_slice::<(TranslationPlaces, Vec<usize>), _>(
            &self.stored,
            bincode::config::standard(),
        )
        .map_err(|_| CodexError::Unreadable)?;
        let mut end = read;
        let each: Vec<StoredTranslation> = sizes
            .into_iter()
            .map(|size| {
                let start = end;
                end += size;

                StoredTranslation { bytes: start..end, decoded: OnceLock::new() }
            })
            .collect();
        if end != self.stored.len() {
            return Err(CodexError::Unreadable);
        }

        Ok(self.translations.get_or_init(|| StoredTranslations { places, each }))
    }

    fn translation(&self, stored: &StoredTranslation) -> Result<Arc<Translation>, CodexError> {
        if let Some(translation) = stored.decoded.get() {
            return Ok(Arc::clone(translation));
        }
        let (mut translation, _) = bincode::serde::decode_from_slice::<Translation, _>(
            &self.stored[stored.bytes.clone()],
            bincode::config::standard(),
        )
        .map_err(|_| CodexError::Unreadable)?;
        translation.relocate(|file_id| self.moved.get(&file_id).cloned());

        Ok(Arc::clone(stored.decoded.get_or_init(|| Arc::new(translation))))
    }

    /// The bytes [`Self::decode`] reads back, which name `release`, the PHP# release that wrote them, and `sources`, the
    /// hash of the library sources it was compiled from, as a crate's metadata names the hash of the crate it holds.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when the codex does not encode.
    pub fn encode(&self, release: &str, sources: [u8; 16]) -> Result<Vec<u8>, OrchestratorError> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(release.as_bytes());
        bytes.push(b'\n');
        bytes.extend(sources);
        bytes.extend(self.summaries.as_bytes());
        bytes.extend(self.declarations.as_bytes());
        let encoded = |error| OrchestratorError::General(format!("The library's codex does not encode: {error}."));
        bytes.extend(
            bincode::serde::encode_to_vec(
                (
                    &self.metadata,
                    &self.classes,
                    &self.summary_table,
                    &self.form_table,
                    &self.overriders,
                    self.entries.len() as u64,
                ),
                bincode::config::standard(),
            )
            .map_err(encoded)?,
        );
        bytes.extend(&*self.entries);
        if self.stored.is_empty() {
            // Each is encoded apart, after the size of each, so a law check decodes those it reaches alone.
            let translations =
                self.translations().map_err(|_| OrchestratorError::General("The codex is damaged.".to_owned()))?;
            let each: Vec<Vec<u8>> = translations
                .iter()
                .map(|translation| bincode::serde::encode_to_vec(translation, bincode::config::standard()))
                .collect::<Result<_, _>>()
                .map_err(encoded)?;
            let sizes: Vec<usize> = each.iter().map(Vec::len).collect();
            let head = (TranslationPlaces::of(&translations), sizes);
            bytes.extend(bincode::serde::encode_to_vec(&head, bincode::config::standard()).map_err(encoded)?);
            bytes.extend(each.into_iter().flatten());
        } else {
            bytes.extend(&*self.stored);
        }

        Ok(bytes)
    }

    /// The codex `bytes` hold, when `release` wrote them, and the hash of the library sources it was compiled from.
    ///
    /// # Errors
    ///
    /// Returns [`CodexError::OtherRelease`] when another release wrote them, and [`CodexError::Unreadable`] when they
    /// hold no codex.
    pub fn decode(bytes: &[u8], release: &str) -> Result<(Self, [u8; 16]), CodexError> {
        Self::of(Bytes::Owned(bytes.to_vec()), release)
    }

    /// The codex [`Self::decode`] gives of the bytes of `file`, read only where a compile reads them.
    ///
    /// # Errors
    ///
    /// Returns the errors [`Self::decode`] returns.
    pub fn map(file: Mapped, release: &str) -> Result<(Self, [u8; 16]), CodexError> {
        Self::of(Bytes::Mapped(file), release)
    }

    fn of(bytes: Bytes, release: &str) -> Result<(Self, [u8; 16]), CodexError> {
        let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or(CodexError::Unreadable)?;
        let end = rest.iter().position(|byte| *byte == b'\n').ok_or(CodexError::Unreadable)?;
        let (written, rest) = rest.split_at(end);
        let rest = rest.get(1..).ok_or(CodexError::Unreadable)?;
        if written != release.as_bytes() {
            return Err(CodexError::OtherRelease(String::from_utf8_lossy(written).into_owned()));
        }
        let (sources, rest) = rest.split_first_chunk::<16>().ok_or(CodexError::Unreadable)?;
        let (summaries, rest) = rest.split_first_chunk::<32>().ok_or(CodexError::Unreadable)?;
        let (declarations, rest) = rest.split_first_chunk::<32>().ok_or(CodexError::Unreadable)?;

        let ((metadata, classes, summary_table, form_table, overriders, entries_size), read) =
            bincode::serde::decode_from_slice::<Head, _>(rest, bincode::config::standard())
                .map_err(|_| CodexError::Unreadable)?;
        let after = rest.get(read..).ok_or(CodexError::Unreadable)?;
        let entries_size = usize::try_from(entries_size).map_err(|_| CodexError::Unreadable)?;
        let (entries, stored) = after.split_at_checked(entries_size).ok_or(CodexError::Unreadable)?;
        let offsets = summary_table.iter().map(|(_, offset)| offset).chain(form_table.iter().map(|(_, offset)| offset));
        if offsets.into_iter().any(|offset| *offset as usize >= entries.len()) {
            return Err(CodexError::Unreadable);
        }

        let (summaries, declarations, sources) =
            (ObjectId::from_bytes(*summaries), ObjectId::from_bytes(*declarations), *sources);
        let end = bytes.len() - stored.len();
        let (entries, stored) = (end - entries.len()..end, end..bytes.len());
        let bytes = Arc::new(bytes);
        let codex = Self::assembled(
            metadata,
            classes,
            summaries,
            declarations,
            Section { bytes: Arc::clone(&bytes), range: entries },
            (summary_table, form_table, overriders),
            Section { bytes, range: stored },
            OnceLock::new(),
        );

        Ok((codex, sources))
    }
}

impl LibrarySummaries for LibraryCodex {
    fn summary(&self, body: &Body) -> Option<&EffectSummary> {
        Self::summary(self, body)
    }

    fn overriders(&self, body: &Body) -> &[Body] {
        self.overrider_index.get(body).map_or(&[], |slot| self.overriders[*slot].1.as_slice())
    }
}

impl LibraryForms for LibraryCodex {
    fn form(&self, name: &[u8]) -> Option<&InlineForm> {
        Self::form(self, name)
    }

    fn forms(&self) -> Vec<(&[u8], &InlineForm)> {
        self.form_table.iter().enumerate().map(|(slot, (name, _))| (name.as_slice(), self.form_at(slot))).collect()
    }
}

/// The ID of the blob of the declarations of each file `metadata` holds, in file order.
#[allow(clippy::little_endian_bytes)]
fn declarations_blob(metadata: &CodebaseMetadata) -> ObjectId {
    let mut signatures: Vec<(&FileId, &Shared<FileSignature>)> = metadata.file_signatures.iter().collect();
    signatures.sort_unstable_by_key(|(file_id, _)| **file_id);
    tracing::debug!("Hashed the declarations of {} library files.", signatures.len());
    let mut bytes = Vec::with_capacity(signatures.len() * 24);
    for (file_id, signature) in signatures {
        bytes.extend(file_id.as_u64().to_le_bytes());
        bytes.extend(unit::declarations_hash(signature));
    }

    ObjectId::of_blob(&bytes)
}

/// Appends `value`, encoded, to `entries`, and gives the offset it starts at.
fn append<T>(entries: &mut Vec<u8>, value: &T) -> u32
where
    T: serde::Serialize,
{
    let offset = u32::try_from(entries.len()).unwrap_or_else(|_| panic!("The library's entries exceed 4 GiB."));
    entries.extend(
        bincode::serde::encode_to_vec(value, bincode::config::standard())
            .unwrap_or_else(|error| panic!("The library's codex does not encode: {error}.")),
    );

    offset
}
