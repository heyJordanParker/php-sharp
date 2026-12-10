use mago_word::word;

use crate::comparator::create_test_codebase;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeString;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeStringKind;
use mago_codex::ttype::atomic::scalar::string::TString;

use mago_codex::ttype::comparator::union_comparator::can_expression_types_be_identical;
use mago_codex::ttype::union::TUnion;

fn can_be_identical(
    codebase: &mago_codex::metadata::CodebaseMetadata,
    first: &TAtomic,
    second: &TAtomic,
    inside_assertion: bool,
    allow_type_coercion: bool,
) -> bool {
    can_expression_types_be_identical(
        codebase,
        &TUnion::from_atomic(first.clone()),
        &TUnion::from_atomic(second.clone()),
        inside_assertion,
        allow_type_coercion,
    )
}

fn class_string_literal(name: &str) -> TAtomic {
    TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::literal(word(name))))
}

fn class_string_any() -> TAtomic {
    TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::any(TClassLikeStringKind::Class)))
}

fn string_literal(value: &str) -> TAtomic {
    TAtomic::Scalar(TScalar::String(TString::known_literal(word(value))))
}

fn general_string() -> TAtomic {
    TAtomic::Scalar(TScalar::String(TString::general()))
}

#[test]
fn literal_class_string_and_mismatching_literal_string_cannot_be_identical() {
    let codebase = create_test_codebase("<?php");
    let class_string = class_string_literal("Baz");
    let string = string_literal("foo");

    assert!(!can_be_identical(&codebase, &class_string, &string, false, false));
    assert!(!can_be_identical(&codebase, &string, &class_string, false, false));
}

#[test]
fn literal_class_string_and_matching_literal_string_can_be_identical() {
    let codebase = create_test_codebase("<?php");
    let class_string = class_string_literal("Baz");
    let string = string_literal("Baz");

    assert!(can_be_identical(&codebase, &class_string, &string, false, false));
    assert!(can_be_identical(&codebase, &string, &class_string, false, false));
}

#[test]
fn literal_class_string_and_literal_string_match_case_insensitively() {
    let codebase = create_test_codebase("<?php");
    let class_string = class_string_literal("Baz");
    let string = string_literal("bAZ");

    assert!(can_be_identical(&codebase, &class_string, &string, false, false));
    assert!(can_be_identical(&codebase, &string, &class_string, false, false));
}

#[test]
fn literal_class_string_and_general_string_can_be_identical() {
    let codebase = create_test_codebase("<?php");
    let class_string = class_string_literal("Baz");
    let string = general_string();

    assert!(can_be_identical(&codebase, &class_string, &string, false, false));
    assert!(can_be_identical(&codebase, &string, &class_string, false, false));
}

#[test]
fn any_class_string_and_literal_string_can_be_identical() {
    let codebase = create_test_codebase("<?php");
    let class_string = class_string_any();
    let string = string_literal("foo");

    assert!(can_be_identical(&codebase, &class_string, &string, false, false));
    assert!(can_be_identical(&codebase, &string, &class_string, false, false));
}
