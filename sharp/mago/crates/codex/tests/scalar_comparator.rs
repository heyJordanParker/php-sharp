use mago_word::word;

use crate::comparator::create_test_codebase;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeString;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeStringKind;
use mago_codex::ttype::atomic::scalar::string::TString;
use mago_codex::ttype::comparator::ComparisonResult;

use mago_codex::ttype::comparator::atomic_comparator::is_contained_by;

fn class_string_literal(name: &str) -> TAtomic {
    TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::literal(word(name))))
}

fn string_literal(value: &str) -> TAtomic {
    TAtomic::Scalar(TScalar::String(TString::known_literal(word(value))))
}

#[test]
fn class_string_is_contained_by_string() {
    let codebase = create_test_codebase("<?php");
    let input = class_string_literal("Foo");
    let container = TAtomic::Scalar(TScalar::String(TString::general()));
    let mut result = ComparisonResult::new();

    assert!(is_contained_by(&codebase, &input, &container, false, &mut result));
}

#[test]
fn class_string_is_contained_by_non_empty_string() {
    let codebase = create_test_codebase("<?php");
    let input = class_string_literal("Foo");
    let container = TAtomic::Scalar(TScalar::String(TString::non_empty()));
    let mut result = ComparisonResult::new();

    assert!(is_contained_by(&codebase, &input, &container, false, &mut result));
}

#[test]
fn class_string_is_not_contained_by_literal_string() {
    let codebase = create_test_codebase("<?php");
    let input = class_string_literal("Foo");
    let container = string_literal("bar");
    let mut result = ComparisonResult::new();

    assert!(!is_contained_by(&codebase, &input, &container, false, &mut result));
}

#[test]
fn class_string_any_is_not_contained_by_literal_string() {
    let codebase = create_test_codebase("<?php");
    let input = TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::any(TClassLikeStringKind::Class)));
    let container = string_literal("bar");
    let mut result = ComparisonResult::new();

    assert!(!is_contained_by(&codebase, &input, &container, false, &mut result));
}

#[test]
fn class_string_is_not_contained_by_callable_string() {
    let codebase = create_test_codebase("<?php class Foo {}");
    let input = class_string_literal("Foo");
    let container = TAtomic::Scalar(TScalar::String(TString::callable()));
    let mut result = ComparisonResult::new();

    assert!(!is_contained_by(&codebase, &input, &container, false, &mut result));
}

#[test]
fn class_string_is_contained_by_callable_string_when_same_named_function_exists() {
    let codebase = create_test_codebase("<?php class Foo {} function Foo(): void {}");
    let input = class_string_literal("Foo");
    let container = TAtomic::Scalar(TScalar::String(TString::callable()));
    let mut result = ComparisonResult::new();

    assert!(is_contained_by(&codebase, &input, &container, false, &mut result));
}
