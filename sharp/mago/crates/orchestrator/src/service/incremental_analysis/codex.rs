//! The standard library's codex: what a project's analysis and lowering read of the library, made when PHP# releases
//! it, so no project scans, analyzes or lowers the library's files again.

use std::sync::Arc;
use std::sync::OnceLock;

use bytes::Bytes;
use mago_analyzer::effects::Body;
use mago_analyzer::effects::EffectSummary;
use mago_analyzer::effects::LibrarySummaries;
use mago_analyzer::effects::overridden_bodies;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::shared::sharing;
use mago_codex::signature::FileSignature;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_objects::ObjectId;
use mago_sharp_bridge::InlineForm;
use mago_sharp_bridge::LibraryForms;
use mago_sharp_bridge::unit;
use mago_sharp_lean::Translation;
use mago_word::Word;

use crate::error::OrchestratorError;
use crate::service::incremental_analysis::summaries_blob;

/// The file of the standard library's `.sharp` folder that holds its codex.
pub const LIBRARY_CODEX: &str = "library.codex";

/// What a codex starts with, before the release that wrote it, a newline and the hash of the sources it was compiled
/// from, which no release holds.
const MAGIC: &[u8; 8] = b"SHARPCDX";

/// Each class-like of the library by its name as written, with the file the release named as its declaring file and
/// whether it is PHP#, in name order.
type Classes = Vec<(Word, FileId, bool)>;

type Tables = (Classes, Vec<(Body, u32)>, Vec<(Vec<u8>, u32)>, Vec<(Body, Vec<Body>)>);

/// The codex's first section, which every analysis reads whole: the scan, its class-likes, the offset of each effect
/// summary by its body and of each inline form by its name in the entries that follow, the library bodies that override
/// each body, and how many bytes the entries take.
type Head = (CodebaseMetadata, Classes, Vec<(Body, u32)>, Vec<(Vec<u8>, u32)>, Vec<(Body, Vec<Body>)>, u64);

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
/// The translations are a last section of its bytes, which [`Self::translations`] decodes when a law check first asks
/// for them.
#[derive(Debug)]
pub struct LibraryCodex {
    pub(crate) metadata: CodebaseMetadata,
    /// What [`Self::classes`] gives, so naming the library's class-likes decodes none of them.
    classes: Classes,
    /// The ID of the blob of the effect summaries, which every edit's effects name starts from, so no edit encodes and
    /// hashes the whole library's summaries again.
    pub(crate) summaries: ObjectId,
    /// The ID of the blob of the declarations of each library file, in file order, which every edit's declarations name
    /// starts from, so no edit hashes a library file's declarations again.
    pub(crate) declarations: ObjectId,
    /// The encoded effect summaries and inline forms, each at the offset its table names.
    entries: Bytes,
    summary_table: Vec<(Body, u32)>,
    summary_index: HashMap<Body, usize>,
    summary_cells: Vec<OnceLock<EffectSummary>>,
    form_table: Vec<(Vec<u8>, u32)>,
    form_index: HashMap<Vec<u8>, usize>,
    form_cells: Vec<OnceLock<InlineForm>>,
    /// Each body with the library bodies that override it, in the order the library's summaries name them.
    overriders: Vec<(Body, Vec<Body>)>,
    overrider_index: HashMap<Body, usize>,
    /// The translations' section as the release wrote it, until [`Self::translations`] decodes it.
    stored: Bytes,
    /// Where [`Self::relocate`] moved each file the translations name, which [`Self::translations`] applies as it
    /// decodes them.
    moved: HashMap<FileId, (FileId, Vec<u8>)>,
    translations: OnceLock<Option<Vec<Arc<Translation>>>>,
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
        let mut classes: Classes = metadata
            .class_likes
            .values()
            .map(|class| (class.original_name, class.span.file_id, class.flags.is_sharp()))
            .collect();
        classes.sort_unstable();

        Self::assembled(
            metadata,
            ObjectId::of_blob(&summaries_blob(&effect_summaries)),
            declarations,
            entries.into(),
            (classes, summary_table, form_table, overriders),
            Bytes::new(),
            OnceLock::from(Some(translations)),
        )
    }

    /// The codex of the parts a release wrote or `decode` read, with the entries not decoded yet.
    fn assembled(
        metadata: CodebaseMetadata,
        summaries: ObjectId,
        declarations: ObjectId,
        entries: Bytes,
        (classes, summary_table, form_table, overriders): Tables,
        stored: Bytes,
        translations: OnceLock<Option<Vec<Arc<Translation>>>>,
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
        self.classes.iter().map(|(name, file_id, _)| (*name, *file_id))
    }

    /// Each class-like of the library, by its name as written and whether it is PHP#, in order.
    pub(crate) fn declared(&self) -> impl Iterator<Item = (Word, bool)> {
        self.classes.iter().map(|(name, _, is_sharp)| (*name, *is_sharp))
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

    /// The Lean translation of each library file, decoded and relocated on the first call, and the same ones on each
    /// call after it.
    ///
    /// # Errors
    ///
    /// Returns [`CodexError::Unreadable`] when the codex's translations are damaged.
    pub fn translations(&self) -> Result<&[Arc<Translation>], CodexError> {
        let read = || {
            let (mut translations, _) =
                bincode::serde::decode_from_slice::<Vec<Translation>, _>(&self.stored, bincode::config::standard())
                    .ok()?;
            let moved = |file_id| self.moved.get(&file_id).cloned();
            for translation in &mut translations {
                translation.relocate(moved);
            }

            Some(translations.into_iter().map(Arc::new).collect())
        };

        self.translations.get_or_init(read).as_deref().ok_or(CodexError::Unreadable)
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
        bytes.extend(&self.entries);
        match self.translations.get().and_then(Option::as_ref) {
            Some(translations) => {
                bytes
                    .extend(bincode::serde::encode_to_vec(translations, bincode::config::standard()).map_err(encoded)?);
            }
            None => bytes.extend(&self.stored),
        }

        Ok(bytes)
    }

    /// The codex `bytes` hold, which shares them, when `release` wrote them, and the hash of the library sources it was compiled from.
    ///
    /// # Errors
    ///
    /// Returns [`CodexError::OtherRelease`] when another release wrote them, and [`CodexError::Unreadable`] when they
    /// hold no codex.
    pub fn decode(bytes: &Bytes, release: &str) -> Result<(Self, [u8; 16]), CodexError> {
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
            sharing(bytes, || bincode::serde::decode_from_slice::<Head, _>(rest, bincode::config::standard()))
                .map_err(|_| CodexError::Unreadable)?;
        let after = rest.get(read..).ok_or(CodexError::Unreadable)?;
        let entries_size = usize::try_from(entries_size).map_err(|_| CodexError::Unreadable)?;
        let (entries, stored) = after.split_at_checked(entries_size).ok_or(CodexError::Unreadable)?;
        let offsets = summary_table.iter().map(|(_, offset)| offset).chain(form_table.iter().map(|(_, offset)| offset));
        if offsets.into_iter().any(|offset| *offset as usize >= entries.len()) {
            return Err(CodexError::Unreadable);
        }

        Ok((
            Self::assembled(
                metadata,
                ObjectId::from_bytes(*summaries),
                ObjectId::from_bytes(*declarations),
                bytes.slice_ref(entries),
                (classes, summary_table, form_table, overriders),
                bytes.slice_ref(stored),
                OnceLock::new(),
            ),
            *sources,
        ))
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
    let mut signatures: Vec<(&FileId, &FileSignature)> = metadata.file_signatures.iter().collect();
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
