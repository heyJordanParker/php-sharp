use mago_word::word;

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeString;
use mago_codex::ttype::atomic::scalar::string::TString;
use mago_codex::ttype::comparator::ComparisonResult;
use mago_codex::ttype::comparator::atomic_comparator::is_contained_by;

use crate::comparator::create_test_codebase;

/// Whether the string `name` is held by the class string that names it, which it is when it is a valid class name.
fn is_valid_class_string(name: &str) -> bool {
    let codebase = create_test_codebase("<?php");
    let input = TAtomic::Scalar(TScalar::String(TString::known_literal(word(name))));
    let container = TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::literal(word(name))));

    is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new())
}

#[test]
fn test_valid_class_string() {
    assert!(is_valid_class_string("A"));
    assert!(is_valid_class_string("_A"));
    assert!(is_valid_class_string("A1"));
    assert!(is_valid_class_string("A\\B"));
    assert!(is_valid_class_string("\\A\\B"));
    assert!(is_valid_class_string("café"));
}

#[test]
fn test_invalid_class_string() {
    assert!(!is_valid_class_string(""));
    assert!(!is_valid_class_string("1A"));
    assert!(!is_valid_class_string("A-B"));
    assert!(!is_valid_class_string("A\\"));
    assert!(!is_valid_class_string("\\"));
    assert!(!is_valid_class_string("A\\\\B"));
    assert!(!is_valid_class_string("A B"));
}
