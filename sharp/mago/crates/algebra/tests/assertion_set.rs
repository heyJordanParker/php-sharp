use mago_codex::assertion::Assertion;

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::scalar::TScalar;

use mago_algebra::assertion_set::*;

fn assert_sets_equal(a: AssertionSet, b: AssertionSet) {
    let mut sorted_a: Vec<_> = a
        .into_iter()
        .map(|mut v| {
            v.sort();
            v
        })
        .collect();
    sorted_a.sort();
    let mut sorted_b: Vec<_> = b
        .into_iter()
        .map(|mut v| {
            v.sort();
            v
        })
        .collect();
    sorted_b.sort();
    assert_eq!(sorted_a, sorted_b, "the clauses are the same up to order");
}

#[test]
fn test_add_or_assertion() {
    // Start with (Truthy) AND (Falsy)
    let mut set = vec![vec![Assertion::Truthy], vec![Assertion::Falsy]];
    // OR with IsString => (Truthy OR IsString) AND (Falsy OR IsString)
    add_or_assertion(&mut set, Assertion::IsType(TAtomic::Scalar(TScalar::string())));
    let expected = vec![
        vec![Assertion::Truthy, Assertion::IsType(TAtomic::Scalar(TScalar::string()))],
        vec![Assertion::Falsy, Assertion::IsType(TAtomic::Scalar(TScalar::string()))],
    ];
    assert_sets_equal(expected, set);
}

#[test]
fn test_add_or_assertion_to_empty() {
    let mut set = vec![];
    add_or_assertion(&mut set, Assertion::IsType(TAtomic::Scalar(TScalar::string())));
    let expected = vec![vec![Assertion::IsType(TAtomic::Scalar(TScalar::string()))]];
    assert_sets_equal(expected, set);
}

#[test]
fn test_add_and_assertion() {
    let mut set = vec![vec![Assertion::Truthy, Assertion::Falsy]];
    add_and_assertion(&mut set, Assertion::IsType(TAtomic::Scalar(TScalar::string())));
    let expected =
        vec![vec![Assertion::Truthy, Assertion::Falsy], vec![Assertion::IsType(TAtomic::Scalar(TScalar::string()))]];
    assert_sets_equal(expected, set);
}

#[test]
fn test_add_and_clause() {
    let mut set = vec![vec![Assertion::Truthy]];
    let or_clause =
        vec![Assertion::IsType(TAtomic::Scalar(TScalar::string())), Assertion::IsType(TAtomic::Scalar(TScalar::int()))];
    add_and_clause(&mut set, &or_clause);
    let expected = vec![
        vec![Assertion::Truthy],
        vec![Assertion::IsType(TAtomic::Scalar(TScalar::string())), Assertion::IsType(TAtomic::Scalar(TScalar::int()))],
    ];
    assert_sets_equal(expected, set);
}

#[test]
fn test_add_and_empty_clause() {
    let mut set = vec![vec![Assertion::Truthy]];
    add_and_clause(&mut set, &[]);
    let expected = vec![vec![]];
    assert_sets_equal(expected, set);
}

#[test]
fn test_negate_simple_or_clause() {
    let initial_cnf = vec![vec![
        Assertion::IsType(TAtomic::Scalar(TScalar::string())),
        Assertion::IsType(TAtomic::Scalar(TScalar::int())),
    ]];
    let expected_cnf = vec![
        vec![Assertion::IsNotType(TAtomic::Scalar(TScalar::string()))],
        vec![Assertion::IsNotType(TAtomic::Scalar(TScalar::int()))],
    ];
    assert_sets_equal(expected_cnf, negate_assertion_set(initial_cnf));
}

#[test]
fn test_negate_simple_and_clause() {
    let initial_cnf = vec![vec![Assertion::Truthy], vec![Assertion::Falsy]];
    let expected_cnf = vec![vec![Assertion::Falsy, Assertion::Truthy]];
    assert_sets_equal(expected_cnf, negate_assertion_set(initial_cnf));
}
