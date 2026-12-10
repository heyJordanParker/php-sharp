use mago_codex::metadata::CodebaseMetadata;
use mago_codex::ttype::TType;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::scalar::int::TInteger;
use mago_codex::ttype::atomic::scalar::string::TString;
use mago_codex::ttype::union::TUnion;
use std::collections::BTreeMap;
use std::sync::Arc;

use mago_codex::ttype::combiner::*;

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::list::TList;
use mago_codex::ttype::atomic::callable::TCallableSignature;
use mago_codex::ttype::atomic::callable::parameter::TCallableParameter;
use mago_codex::ttype::atomic::scalar::TScalar;

#[test]
fn test_combine_boolean_lists() {
    let types = vec![
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::r#false())))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::r#true())))),
        ])))),
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::r#true())))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::r#false())))),
        ])))),
    ];

    let combined =
        combine(types, &CodebaseMetadata::default(), CombinerOptions::default().with_overwrite_empty_array());

    assert_eq!(combined.len(), 2);
    assert!(matches!(combined[0], TAtomic::Array(TArray::List(_))));
    assert!(matches!(combined[1], TAtomic::Array(TArray::List(_))));
}

#[test]
fn test_combine_integer_lists() {
    let types = vec![
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(1)))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(2)))))),
        ])))),
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(2)))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(1)))))),
        ])))),
    ];

    let combined =
        combine(types, &CodebaseMetadata::default(), CombinerOptions::default().with_overwrite_empty_array());

    assert_eq!(combined.len(), 2);
    assert!(matches!(combined[0], TAtomic::Array(TArray::List(_))));
    assert!(matches!(combined[1], TAtomic::Array(TArray::List(_))));
}

#[test]
fn test_combine_string_lists() {
    let types = vec![
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::String(TString::known_literal("a".into())))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::String(TString::known_literal("b".into())))))),
        ])))),
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::String(TString::known_literal("b".into())))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::String(TString::known_literal("a".into())))))),
        ])))),
    ];

    let combined =
        combine(types, &CodebaseMetadata::default(), CombinerOptions::default().with_overwrite_empty_array());

    assert_eq!(combined.len(), 2);
    assert!(matches!(combined[0], TAtomic::Array(TArray::List(_))));
    assert!(matches!(combined[1], TAtomic::Array(TArray::List(_))));
}

#[test]
fn test_combine_mixed_literal_lists() {
    let types = vec![
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(1)))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::String(TString::known_literal("a".into())))))),
        ])))),
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::String(TString::known_literal("b".into())))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(2)))))),
        ])))),
    ];

    let combined =
        combine(types, &CodebaseMetadata::default(), CombinerOptions::default().with_overwrite_empty_array());

    assert_eq!(combined.len(), 2);
    assert!(matches!(combined[0], TAtomic::Array(TArray::List(_))));
    assert!(matches!(combined[1], TAtomic::Array(TArray::List(_))));
}

#[test]
fn test_combine_list_with_generic_list() {
    let types = vec![
        TAtomic::Array(TArray::List(TList::from_known_elements(BTreeMap::from_iter([
            (0, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(1)))))),
            (1, (false, TUnion::from_atomic(TAtomic::Scalar(TScalar::Integer(TInteger::literal(2)))))),
        ])))),
        TAtomic::Array(TArray::List(TList::new(Arc::new(TUnion::from_atomic(TAtomic::Scalar(TScalar::int())))))), // list<int>
    ];

    let combined =
        combine(types, &CodebaseMetadata::default(), CombinerOptions::default().with_overwrite_empty_array());

    // Expecting list{1,2} and list<int> = list<int>
    assert_eq!(combined.len(), 1);

    let TAtomic::Array(TArray::List(list_type)) = &combined[0] else {
        panic!("Expected a list type");
    };

    let Some(known_elements) = &list_type.known_elements else {
        panic!("Expected known elements");
    };

    assert!(!list_type.is_non_empty());
    assert!(list_type.known_count.is_none());
    assert!(list_type.element_type.is_int());

    assert_eq!(known_elements.len(), 2);
    assert!(known_elements.contains_key(&0));
    assert!(known_elements.contains_key(&1));

    let Some(first_element) = known_elements.get(&0) else {
        panic!("Expected first element");
    };

    let Some(second_element) = known_elements.get(&1) else {
        panic!("Expected second element");
    };

    assert!(first_element.1.is_int());
    assert!(second_element.1.is_int());
}

#[test]
fn test_combine_signatures_of_one_id_keeps_the_sharp_rule_and_the_effects_of_both() {
    let strings = TUnion::from_atomic(TAtomic::Array(TArray::List(TList::new(Arc::new(TUnion::from_atomic(
        TAtomic::Scalar(TScalar::string()),
    ))))));
    let php = TCallableSignature::new(false, true)
        .with_parameters(vec![TCallableParameter::new(Some(Arc::new(strings)), false, false, false)])
        .with_return_type(Some(Arc::new(TUnion::from_atomic(TAtomic::Scalar(TScalar::int())))));
    let sharp = |effects: &[&str]| TCallableSignature {
        effects: Some(effects.iter().map(mago_word::word).collect()),
        ..php.clone()
    };
    let atomic = |signature: &TCallableSignature| TAtomic::Callable(TCallable::Signature(signature.clone()));
    let combined = |first: &TCallableSignature, second: &TCallableSignature| {
        combine(vec![atomic(first), atomic(second)], &CodebaseMetadata::default(), CombinerOptions::default())
    };

    assert_eq!(combined(&sharp(&[]), &php), [atomic(&sharp(&[]))]);
    assert_eq!(combined(&php, &sharp(&[])), [atomic(&sharp(&[]))]);
    assert_eq!(combined(&php, &sharp(&["Sharp\\Http"])), [atomic(&sharp(&["Sharp\\Http"]))]);
    assert_eq!(combined(&sharp(&["Sharp\\Http"]), &php), [atomic(&sharp(&["Sharp\\Http"]))]);
    assert_eq!(
        combined(&sharp(&["Sharp\\Http"]), &sharp(&["Sharp\\Mail", "sharp\\http"])),
        [atomic(&sharp(&["Sharp\\Http", "Sharp\\Mail"]))]
    );
    assert_eq!(
        combined(&sharp(&["Sharp\\Mail", "sharp\\http"]), &sharp(&["Sharp\\Http"])),
        [atomic(&sharp(&["Sharp\\Mail", "sharp\\http"]))]
    );
}

#[test]
fn test_combine_keeps_sharp_signatures_of_one_id_apart_when_they_run_different_bodies() {
    let php = TCallableSignature::new(false, true)
        .with_return_type(Some(Arc::new(TUnion::from_atomic(TAtomic::Scalar(TScalar::int())))));
    let sharp = TCallableSignature { effects: Some(Vec::new()), ..php.clone() };
    let lambda = |name: &str| FunctionLikeIdentifier::Closure(mago_word::word(name));
    let atomic = |signature: &TCallableSignature, source: Option<FunctionLikeIdentifier>| {
        TAtomic::Callable(TCallable::Signature(signature.clone().with_source(source)))
    };
    let combined = |first: TAtomic, second: TAtomic| {
        let mut combined = combine(vec![first, second], &CodebaseMetadata::default(), CombinerOptions::default());
        combined.sort();
        combined
    };
    let sorted = |mut atomics: Vec<TAtomic>| {
        atomics.sort();
        atomics
    };

    assert_eq!(
        combined(atomic(&sharp, Some(lambda("a"))), atomic(&sharp, Some(lambda("b")))),
        sorted(vec![atomic(&sharp, Some(lambda("a"))), atomic(&sharp, Some(lambda("b")))])
    );
    assert_eq!(
        combined(atomic(&sharp, Some(lambda("a"))), atomic(&sharp, None)),
        sorted(vec![atomic(&sharp, Some(lambda("a"))), atomic(&sharp, None)])
    );
    assert_eq!(
        combined(atomic(&sharp, Some(lambda("a"))), atomic(&sharp, Some(lambda("a")))),
        [atomic(&sharp, Some(lambda("a")))]
    );
    assert_eq!(combined(atomic(&php, Some(lambda("a"))), atomic(&php, Some(lambda("b")))).len(), 1);
}

#[test]
fn test_the_error_type_absorbs_every_union_it_joins_and_shows_nothing() {
    let list = |element: TScalar| {
        TAtomic::Array(TArray::List(TList::new(Arc::new(TUnion::from_atomic(TAtomic::Scalar(element))))))
    };
    let types = vec![TAtomic::Scalar(TScalar::string()), TAtomic::Error, list(TScalar::int()), list(TScalar::string())];
    let codebase = CodebaseMetadata::default();

    assert_eq!(combine(types.clone(), &codebase, CombinerOptions::default()), [TAtomic::Error]);
    assert_eq!(combine_preserving_array_shapes(types, &codebase, CombinerOptions::default()), [TAtomic::Error]);
    assert_eq!(TAtomic::Error.get_id(), mago_word::word(""));
}
