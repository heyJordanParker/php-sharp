//! The standard library's codex: what a project's analysis and lowering read of the library, made when PHP# releases
//! it, so no project scans, analyzes or lowers the library's files again.

use std::sync::Arc;
use std::sync::OnceLock;

use mago_analyzer::effects::EffectSummary;
use mago_codex::metadata::CodebaseMetadata;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_sharp_bridge::InlineForm;
use mago_sharp_lean::Translation;
use mago_word::Word;

use crate::error::OrchestratorError;

/// The file of the standard library's `.sharp` folder that holds its codex.
pub const LIBRARY_CODEX: &str = "library.codex";

/// What a codex starts with, before the release that wrote it, a newline and the hash of the sources it was compiled
/// from, which no release holds.
const MAGIC: &[u8; 8] = b"SHARPCDX";

/// The codex's first section: the scan, the effect summaries and the inline forms, which every analysis reads.
type Sections = (CodebaseMetadata, Vec<EffectSummary>, Vec<(Vec<u8>, InlineForm)>);

/// The standard library as one release compiled it.
///
/// It holds the scan of its files, each method's return as the analysis of its body gave it, what each of its bodies
/// does by itself, the inline forms its lowering gave, which a project's lowering inlines, and the Lean translation of
/// each of its files with every declaration a project's law may reach, which a project's laws take as Lean's compiled
/// modules are imported by what a downstream file uses.
///
/// The translations are a second section of its bytes, which [`Self::translations`] decodes when a law check first asks
/// for them, as a crate's metadata decodes a value when it is first read.
#[derive(Debug, Default)]
pub struct LibraryCodex {
    pub(crate) metadata: CodebaseMetadata,
    pub(crate) effect_summaries: Vec<EffectSummary>,
    pub(crate) forms: Vec<(Vec<u8>, InlineForm)>,
    /// The translations' section as the release wrote it, until [`Self::translations`] decodes it.
    stored: Vec<u8>,
    /// Where [`Self::relocate`] moved each file the translations name, which [`Self::translations`] applies as it
    /// decodes them.
    moved: HashMap<FileId, (FileId, Vec<u8>)>,
    translations: OnceLock<Vec<Arc<Translation>>>,
}

/// Why a codex can't be read.
#[derive(Debug, PartialEq, Eq)]
pub enum CodexError {
    /// The bytes are not a codex, or a damaged one.
    Unreadable,
    /// Another release wrote it, named here.
    OtherRelease(String),
}

impl LibraryCodex {
    /// A codex of the library a release compiled, with the `translations` it made.
    #[must_use]
    pub fn new(
        metadata: CodebaseMetadata,
        effect_summaries: Vec<EffectSummary>,
        forms: Vec<(Vec<u8>, InlineForm)>,
        translations: Vec<Arc<Translation>>,
    ) -> Self {
        Self {
            metadata,
            effect_summaries,
            forms,
            stored: Vec::new(),
            moved: HashMap::default(),
            translations: OnceLock::from(translations),
        }
    }

    /// Each class-like of the library, by its PHP name, with the file the release named as its declaring file.
    pub fn classes(&self) -> impl Iterator<Item = (Word, FileId)> {
        self.metadata.class_likes.values().map(|class| (class.original_name, class.span.file_id))
    }

    /// Keeps `moved`, which names each file the codex's translations name as [`Translation::relocate`] takes it: the
    /// release wrote them where the library's package is the workspace, and a project installs the package in its own
    /// folder. [`Self::translations`] applies it as it decodes them.
    pub fn relocate(&mut self, moved: HashMap<FileId, (FileId, Vec<u8>)>) {
        self.moved = moved;
    }

    /// The Lean translation of each library file, decoded and relocated on the first call, and the same ones on each
    /// call after it.
    ///
    /// # Errors
    ///
    /// Returns [`CodexError::Unreadable`] when the codex's translations are damaged.
    pub fn translations(&self) -> Result<&[Arc<Translation>], CodexError> {
        if let Some(translations) = self.translations.get() {
            return Ok(translations);
        }
        let (mut translations, _) =
            bincode::serde::decode_from_slice::<Vec<Translation>, _>(&self.stored, bincode::config::standard())
                .map_err(|_| CodexError::Unreadable)?;
        let moved = |file_id| self.moved.get(&file_id).cloned();
        for translation in &mut translations {
            translation.relocate(moved);
        }

        Ok(self.translations.get_or_init(|| translations.into_iter().map(Arc::new).collect()))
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
        let encoded = |error| OrchestratorError::General(format!("The library's codex does not encode: {error}."));
        bytes.extend(
            bincode::serde::encode_to_vec(
                (&self.metadata, &self.effect_summaries, &self.forms),
                bincode::config::standard(),
            )
            .map_err(encoded)?,
        );
        match self.translations.get() {
            Some(translations) => {
                bytes
                    .extend(bincode::serde::encode_to_vec(translations, bincode::config::standard()).map_err(encoded)?);
            }
            None => bytes.extend(&self.stored),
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
        let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or(CodexError::Unreadable)?;
        let end = rest.iter().position(|byte| *byte == b'\n').ok_or(CodexError::Unreadable)?;
        let (written, rest) = rest.split_at(end);
        let rest = rest.get(1..).ok_or(CodexError::Unreadable)?;
        if written != release.as_bytes() {
            return Err(CodexError::OtherRelease(String::from_utf8_lossy(written).into_owned()));
        }
        let (sources, rest) = rest.split_first_chunk::<16>().ok_or(CodexError::Unreadable)?;

        let ((metadata, effect_summaries, forms), read) =
            bincode::serde::decode_from_slice::<Sections, _>(rest, bincode::config::standard())
                .map_err(|_| CodexError::Unreadable)?;
        let stored = rest.get(read..).ok_or(CodexError::Unreadable)?.to_vec();

        Ok((
            Self {
                metadata,
                effect_summaries,
                forms,
                stored,
                moved: HashMap::default(),
                translations: OnceLock::new(),
            },
            *sources,
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_codex_decodes_for_the_release_that_wrote_it_and_names_that_release_to_any_other() {
        let bytes = LibraryCodex::default().encode("1.2.3", [7; 16]).unwrap();

        assert_eq!(LibraryCodex::decode(&bytes, "1.2.3").unwrap().1, [7; 16]);
        assert_eq!(LibraryCodex::decode(&bytes, "1.2.4").unwrap_err(), CodexError::OtherRelease("1.2.3".to_owned()));
        assert_eq!(LibraryCodex::decode(b"not a codex", "1.2.3").unwrap_err(), CodexError::Unreadable);
    }

    /// A translation of the file `file` named `name`, with no declaration, as its bytes give it.
    fn translation(file: FileId, name: &[u8]) -> Translation {
        let bytes = bincode::serde::encode_to_vec(
            (file, name.to_vec(), None::<()>, Vec::<()>::new(), Vec::<()>::new()),
            bincode::config::standard(),
        )
        .unwrap();

        bincode::serde::decode_from_slice(&bytes, bincode::config::standard()).unwrap().0
    }

    #[test]
    fn a_codex_relocates_its_translations_when_first_asked_for_them() {
        let (a, b) = (FileId::new(b"a.sharp"), FileId::new(b"b.sharp"));
        let codex = LibraryCodex::new(
            CodebaseMetadata::default(),
            Vec::new(),
            Vec::new(),
            vec![Arc::new(translation(a, b"a.sharp"))],
        );
        let bytes = codex.encode("1.2.3", [7; 16]).unwrap();
        let (mut decoded, _) = LibraryCodex::decode(&bytes, "1.2.3").unwrap();
        decoded.relocate(HashMap::from_iter([(a, (b, b"b.sharp".to_vec()))]));

        let first = decoded.translations().unwrap();
        let moved = bincode::serde::encode_to_vec(&*first[0], bincode::config::standard()).unwrap();
        let expected = bincode::serde::encode_to_vec(translation(b, b"b.sharp"), bincode::config::standard()).unwrap();

        assert_eq!(first.len(), 1);
        assert_eq!(moved, expected);
        assert!(std::ptr::eq(first, decoded.translations().unwrap()));
    }

    #[test]
    fn a_codex_whose_translations_are_damaged_loads_and_refuses_them_when_asked() {
        let file = FileId::new(b"a.sharp");
        let codex = LibraryCodex::new(
            CodebaseMetadata::default(),
            Vec::new(),
            Vec::new(),
            vec![Arc::new(translation(file, b"a.sharp"))],
        );
        let bytes = codex.encode("1.2.3", [7; 16]).unwrap();

        let (damaged, sources) = LibraryCodex::decode(&bytes[..bytes.len() - 3], "1.2.3").unwrap();

        assert_eq!(sources, [7; 16]);
        assert_eq!(damaged.translations().unwrap_err(), CodexError::Unreadable);
    }
}
