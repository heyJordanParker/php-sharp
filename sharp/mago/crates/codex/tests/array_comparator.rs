use std::collections::BTreeMap;
use std::sync::Arc;

use mago_word::word;

use crate::comparator::assert_is_contained_by;
use crate::comparator::create_test_codebase;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::array::key::ArrayKey;
use mago_codex::ttype::atomic::array::keyed::TKeyedArray;
use mago_codex::ttype::comparator::ComparisonResult;
use mago_codex::ttype::get_arraykey;
use mago_codex::ttype::get_int;
use mago_codex::ttype::get_literal_string;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::get_string;
use mago_codex::ttype::union::TUnion;

fn t_keyed(arr: TKeyedArray) -> TUnion {
    TUnion::from_atomic(TAtomic::Array(TArray::Keyed(arr)))
}

#[test]
fn test_sealed_array_missing_required_key_in_unsealed_container() {
    let codebase = create_test_codebase("<?php");

    // array{'foo': 'bar'}
    let input =
        t_keyed(TKeyedArray::new().with_known_items(BTreeMap::from([(
            ArrayKey::String(word("foo")),
            (false, get_literal_string(word("bar"))),
        )])));

    // array{'required_field': string, ...<array-key, mixed>}
    let container = t_keyed(
        TKeyedArray::new()
            .with_known_items(BTreeMap::from([(ArrayKey::String(word("required_field")), (false, get_string()))]))
            .with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())),
    );

    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_sealed_subset_contained_in_superset_with_optional() {
    let codebase = create_test_codebase("<?php");
    // array{'a': string}
    let input = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    // array{'a': string, 'b'?: int}
    let container = t_keyed(TKeyedArray::new().with_known_items(BTreeMap::from([
        (ArrayKey::String(word("a")), (false, get_string())),
        (ArrayKey::String(word("b")), (true, get_int())),
    ])));
    assert_is_contained_by(&codebase, &input, &container, true, &mut ComparisonResult::new());
}

#[test]
fn test_sealed_superset_not_contained_in_subset() {
    let codebase = create_test_codebase("<?php");
    // array{'a': string, 'b'?: int}
    let input = t_keyed(TKeyedArray::new().with_known_items(BTreeMap::from([
        (ArrayKey::String(word("a")), (false, get_string())),
        (ArrayKey::String(word("b")), (true, get_int())),
    ])));
    // array{'a': string}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_empty_sealed_array_contained_in_optional_shape() {
    let codebase = create_test_codebase("<?php");
    // array{}
    let input = t_keyed(TKeyedArray::new());
    // array{'a'?: string}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (true, get_string()))])),
    );
    assert_is_contained_by(&codebase, &input, &container, true, &mut ComparisonResult::new());
}

#[test]
fn test_empty_sealed_array_not_contained_in_required_shape() {
    let codebase = create_test_codebase("<?php");
    // array{}
    let input = t_keyed(TKeyedArray::new());
    // array{'a': string}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_optional_property_does_not_satisfy_required() {
    let codebase = create_test_codebase("<?php");
    // array{'a'?: string}
    let input = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (true, get_string()))])),
    );
    // array{'a': string}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_unsealed_compatible_generics() {
    let codebase = create_test_codebase("<?php");
    // array<string, int>
    let input = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_string()), Arc::new(get_int())));
    // array<array-key, mixed>
    let container = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())));
    assert_is_contained_by(&codebase, &input, &container, true, &mut ComparisonResult::new());
}

#[test]
fn test_unsealed_incompatible_value_generic() {
    let codebase = create_test_codebase("<?php");
    // array<string, int>
    let input = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_string()), Arc::new(get_int())));
    // array<array-key, string>
    let container = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_string())));
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_unsealed_incompatible_key_generic() {
    let codebase = create_test_codebase("<?php");
    // array<array-key, int>
    let input = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_int())));
    // array<string, int>
    let container = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_string()), Arc::new(get_int())));
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_sealed_contained_in_compatible_unsealed() {
    let codebase = create_test_codebase("<?php");
    // array{'a': string}
    let input = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    // array<array-key, mixed>
    let container = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())));
    assert_is_contained_by(&codebase, &input, &container, true, &mut ComparisonResult::new());
}

#[test]
fn test_sealed_not_contained_in_incompatible_unsealed() {
    let codebase = create_test_codebase("<?php");
    // array{'a': string}
    let input = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    // array<array-key, int>
    let container = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_int())));
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_sealed_contained_in_compatible_mixed() {
    let codebase = create_test_codebase("<?php");
    // array{'a': string, 'b': int}
    let input = t_keyed(TKeyedArray::new().with_known_items(BTreeMap::from([
        (ArrayKey::String(word("a")), (false, get_string())),
        (ArrayKey::String(word("b")), (false, get_int())),
    ])));
    // array{'a': string, ...<array-key, int>}
    let container = t_keyed(
        TKeyedArray::new()
            .with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))]))
            .with_parameters(Arc::new(get_arraykey()), Arc::new(get_int())),
    );
    assert_is_contained_by(&codebase, &input, &container, true, &mut ComparisonResult::new());
}

#[test]
fn test_sealed_not_contained_in_incompatible_mixed() {
    let codebase = create_test_codebase("<?php");
    // array{'a': string, 'b': string}
    let input = t_keyed(TKeyedArray::new().with_known_items(BTreeMap::from([
        (ArrayKey::String(word("a")), (false, get_string())),
        (ArrayKey::String(word("b")), (false, get_string())),
    ])));
    // array{'a': string, ...<array-key, int>}
    let container = t_keyed(
        TKeyedArray::new()
            .with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))]))
            .with_parameters(Arc::new(get_arraykey()), Arc::new(get_int())),
    );
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_unsealed_does_not_satisfy_required_sealed() {
    let codebase = create_test_codebase("<?php");
    // array<array-key, string>
    let input = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_string())));
    // array{'a': string}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_unsealed_does_not_satisfy_incompatible_sealed() {
    let codebase = create_test_codebase("<?php");
    // array<array-key, string>
    let input = t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_string())));
    // array{'a': int}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_int()))])),
    );
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_non_empty_array_is_subtype_of_array() {
    let codebase = create_test_codebase("<?php");
    // non-empty-array<array-key, mixed>
    let input =
        t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())).with_non_empty(true));
    // array<array-key, mixed>
    let container = t_keyed(
        TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())).with_non_empty(false),
    );
    assert_is_contained_by(&codebase, &input, &container, true, &mut ComparisonResult::new());
}

#[test]
fn test_array_is_not_subtype_of_non_empty_array() {
    let codebase = create_test_codebase("<?php");
    // array<array-key, mixed>
    let input = t_keyed(
        TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())).with_non_empty(false),
    );
    // non-empty-array<array-key, mixed>
    let container =
        t_keyed(TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())).with_non_empty(true));
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_potentially_empty_array_not_contained_in_definitely_non_empty() {
    let codebase = create_test_codebase("<?php");
    // array<array-key, mixed>
    let input = t_keyed(
        TKeyedArray::new_with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())).with_non_empty(false),
    );
    // array{'a': string}
    let container = t_keyed(
        TKeyedArray::new().with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))])),
    );

    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}

#[test]
fn test_unsealed_input_with_conflicting_optional_key_in_container() {
    let codebase = create_test_codebase("<?php");

    // input: array{'a': string, ...<array-key, string>}
    let input = t_keyed(
        TKeyedArray::new()
            .with_known_items(BTreeMap::from([(ArrayKey::String(word("a")), (false, get_string()))]))
            .with_parameters(Arc::new(get_arraykey()), Arc::new(get_string())),
    );

    // container: array{'a': string, 'b'?: int, ...<array-key, mixed>}
    let container = t_keyed(
        TKeyedArray::new()
            .with_known_items(BTreeMap::from([
                (ArrayKey::String(word("a")), (false, get_string())),
                (ArrayKey::String(word("b")), (true, get_int())),
            ]))
            .with_parameters(Arc::new(get_arraykey()), Arc::new(get_mixed())),
    );

    // This should be false, because input could have a key 'b' which would be a string,
    // but the container requires 'b' to be an int.
    assert_is_contained_by(&codebase, &input, &container, false, &mut ComparisonResult::new());
}
