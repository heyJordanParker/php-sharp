#![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]

use mago_orchestrator::service::incremental_analysis::codex::CodexError;
use mago_orchestrator::service::incremental_analysis::codex::LibraryCodex;
use std::sync::Arc;
use std::sync::OnceLock;
use mago_analyzer::effects::EffectSummary;
use mago_codex::metadata::CodebaseMetadata;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_sharp_bridge::InlineForm;
use mago_sharp_lean::Translation;
use mago_word::Word;
use mago_orchestrator::error::OrchestratorError;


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
