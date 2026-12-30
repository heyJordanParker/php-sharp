use std::cmp::Ordering;
use std::mem::ManuallyDrop;

use sharp_runtime::ValueError;
use sharp_runtime::array::Compared;
use sharp_runtime::array::Given;
use sharp_runtime::array::Matched;
use sharp_runtime::array::array_chunk;
use sharp_runtime::array::array_combine;
use sharp_runtime::array::array_count_values;
use sharp_runtime::array::array_diff;
use sharp_runtime::array::array_diff_key;
use sharp_runtime::array::array_fill;
use sharp_runtime::array::array_fill_keys;
use sharp_runtime::array::array_filter;
use sharp_runtime::array::array_find;
use sharp_runtime::array::array_flip;
use sharp_runtime::array::array_is_list;
use sharp_runtime::array::array_key_first;
use sharp_runtime::array::array_keys;
use sharp_runtime::array::array_map;
use sharp_runtime::array::array_merge;
use sharp_runtime::array::array_pad;
use sharp_runtime::array::array_product;
use sharp_runtime::array::array_rand;
use sharp_runtime::array::array_reduce;
use sharp_runtime::array::array_replace;
use sharp_runtime::array::array_reverse;
use sharp_runtime::array::array_search;
use sharp_runtime::array::array_shift;
use sharp_runtime::array::array_slice;
use sharp_runtime::array::array_splice;
use sharp_runtime::array::array_sum;
use sharp_runtime::array::array_udiff;
use sharp_runtime::array::array_udiff_assoc;
use sharp_runtime::array::array_uintersect;
use sharp_runtime::array::array_unique;
use sharp_runtime::array::array_unshift;
use sharp_runtime::array::array_values;
use sharp_runtime::array::implode;
use sharp_runtime::array::in_array;
use sharp_runtime::builtin::sharp_list_sorted_words_by_floats;
use sharp_runtime::builtin::sharp_list_sorted_words_by_ints;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::mixed::key_of;
use sharp_runtime::sort::SORT_NATURAL;
use sharp_runtime::sort::SORT_REGULAR;
use sharp_runtime::sort::SORT_STRING;
use sharp_runtime::sort::ksort;
use sharp_runtime::sort::rsort;
use sharp_runtime::sort::sort;
use sharp_runtime::sort::usort;
use sharp_runtime::value::Key;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;

fn key(text: &str) -> Key {
    key_of(&Text::new(text.as_bytes().to_vec()))
}

/// `[10 => "a", "n" => 2, 11 => true]`.
fn mixed_keys() -> Array {
    let mut array = Array::new();
    array.insert(Key::Word(10), Mixed::text(b"a"));
    array.insert(key("n"), Mixed::Int(2));
    array.push(Mixed::Bool(true));

    array
}

fn shown(array: &Array) -> String {
    let entry = |(key, value): (Key, Mixed)| {
        let key = match key {
            Key::Word(word) => word.to_string(),
            Key::Text(text) => String::from_utf8_lossy(&text).into_owned(),
            Key::Object(_) => unreachable!("an array of PHP values has no key that is an object"),
        };
        format!("{key}={}", String::from_utf8_lossy(&implode(b"", &Array::list([value]), &mut |_| {})))
    };

    array.iter().map(entry).collect::<Vec<_>>().join(" ")
}

#[test]
fn an_array_keeps_its_order_and_numbers_a_pushed_value_after_its_largest_key() {
    assert_eq!(shown(&mixed_keys()), "10=a n=2 11=1");
    assert_eq!((key("5"), key("-5"), key("05"), key("-0")), (Key::Word(5), Key::Word(-5), key("05"), key("-0")));
    assert!(matches!((key("05"), key("-0")), (Key::Text(_), Key::Text(_))));
    let mut copy = mixed_keys();
    let original = copy.clone();
    copy.remove(&key("n"));
    assert_eq!((shown(&copy), shown(&original)), ("10=a 11=1".to_owned(), "10=a n=2 11=1".to_owned()));
}

#[test]
fn array_functions_keep_string_keys_and_number_the_others_anew() {
    let array = mixed_keys();
    assert_eq!(shown(&array_values(&array)), "0=a 1=2 2=1");
    assert_eq!(shown(&array_keys(&array, None, false)), "0=10 1=n 2=11");
    assert_eq!(shown(&array_merge(&[array.clone(), array.clone()])), "0=a n=2 1=1 2=a 3=1");
    assert_eq!(shown(&array_reverse(&array, false)), "0=1 n=2 1=a");
    assert_eq!(shown(&array_slice(&array, -2, Some(1), true)), "n=2");
    assert_eq!(shown(&array_flip(&array_values(&array), &mut |_| {})), "a=0 2=1");
    assert_eq!(shown(&array_fill_keys(&array_keys(&array, None, false), &Mixed::Int(0), &mut |_| {})), "10=0 n=0 11=0");
    let mut warn = |_: &str| {};
    assert_eq!(
        array_combine(&array, &Array::new(), &mut warn).map(|combined| shown(&combined)),
        Err(ValueError(
            "array_combine(): Argument #1 ($keys) and argument #2 ($values) must have the same number of elements"
        ))
    );
}

#[test]
fn a_value_is_found_loosely_or_strictly() {
    let array = mixed_keys();
    let one = Mixed::Int(1);
    assert!(in_array(&one, &array, false));
    assert!(!in_array(&one, &array, true));
    assert_eq!(array_search(&Mixed::text(b"2.0"), &array, false).map(|key| key.to_bool()), Some(true));
    assert!(!Mixed::text(b"abc").equals(&Mixed::Int(0)));
    assert!(Mixed::text(b"1e3").equals(&Mixed::text(b"1000")));
    assert!(!Mixed::text(b"9223372036854775808").equals(&Mixed::text(b"9223372036854775807")));
}

#[test]
fn taking_entries_out_numbers_the_int_keys_that_are_left() {
    let mut popped = mixed_keys();
    assert_eq!(popped.pop().map(|value| value.to_bool()), Some(true));
    popped.push(Mixed::Int(3));
    assert_eq!(shown(&popped), "10=a n=2 11=3");
    let mut shifted = mixed_keys();
    array_shift(&mut shifted);
    assert_eq!(shown(&shifted), "n=2 0=1");
    let mut unshifted = mixed_keys();
    array_unshift(&mut unshifted, &[Mixed::Int(7)]);
    assert_eq!(shown(&unshifted), "0=7 1=a n=2 2=1");
    let mut spliced = mixed_keys();
    let removed = array_splice(&mut spliced, 1, Some(1), &Array::list([Mixed::text(b"r")]));
    assert_eq!((shown(&spliced), shown(&removed)), ("0=a 1=r 2=1".to_owned(), "n=2".to_owned()));
}

#[test]
fn a_negative_key_starts_the_numbering_after_it() {
    let mut array = Array::new();
    array.insert(Key::Word(-5), Mixed::Int(1));
    array.push(Mixed::Int(2));
    assert_eq!(shown(&array), "-5=1 -4=2");
}

#[test]
fn arrays_are_joined_filled_and_cut() {
    let array = mixed_keys();
    let other = Array::list([Mixed::Int(2)]);
    let mut warn = |_: &str| {};
    assert_eq!(shown(&array_diff(&array, std::slice::from_ref(&other), &mut warn)), "10=a 11=1");
    assert_eq!(shown(&array_diff_key(&array, &[mixed_keys()])), "");
    assert_eq!(shown(&array_unique(&array_merge(&[array.clone(), array.clone()]), &mut warn)), "0=a n=2 1=1");
    assert_eq!(array_pad(&other, -3, &Mixed::Int(0)).map(|padded| shown(&padded)), Ok("0=0 1=0 2=2".to_owned()));
    assert_eq!(shown(&array_replace(&other, std::slice::from_ref(&array))), "0=2 10=a n=2 11=1");
    assert_eq!(shown(&array_count_values(&Array::list([Mixed::Int(2), Mixed::Int(2)]), &mut warn)), "2=2");
    assert_eq!(array_fill(-2, 2, &Mixed::Int(9)).map(|filled| shown(&filled)), Ok("-2=9 -1=9".to_owned()));
    assert_eq!(
        array_chunk(&array, 0, false).map(|chunks| chunks.len()),
        Err(ValueError("array_chunk(): Argument #2 ($length) must be greater than 0"))
    );
    assert!(array_is_list(&other));
    assert!(!array_is_list(&array));
}

#[test]
fn a_callback_sees_each_entry_in_order() {
    let array = mixed_keys();
    let mut boxed = |args: &[Mixed]| Mixed::Bool(args[0].equals(&Mixed::Int(2)));
    assert_eq!(shown(&array_filter(&array, Some(&mut boxed), Given::Value)), "n=2 11=1");
    assert_eq!(shown(&array_map(&mut boxed, &array)), "10= n=1 11=1");
    assert_eq!(array_find(&array, &mut boxed, true).map(|found| found.1.to_bool()), Some(true));
    let counted = array_reduce(&array, &mut |args| Mixed::Int(int(&args[0]) + 1), Mixed::Int(0));
    assert_eq!(int(&counted), 3);
}

fn int(value: &Mixed) -> i64 {
    match value {
        Mixed::Int(int) => *int,
        _ => 0,
    }
}

#[test]
fn a_list_becomes_keyed_and_a_copy_keeps_what_it_held() {
    let mut list = Array::list([Mixed::Int(1), Mixed::Int(2), Mixed::Int(3)]);
    let held = list.clone();
    list.insert(Key::Word(1), Mixed::Int(9));
    assert_eq!((shown(&list), shown(&held)), ("0=1 1=9 2=3".to_owned(), "0=1 1=2 2=3".to_owned()));
    list.remove(&Key::Word(2));
    list.push(Mixed::Int(4));
    assert_eq!(shown(&list), "0=1 1=9 3=4");
    let mut emptied = Array::list([Mixed::Int(1)]);
    emptied.pop();
    emptied.insert(Key::Word(-5), Mixed::Int(1));
    emptied.push(Mixed::Int(2));
    assert_eq!(shown(&emptied), "-5=1 0=2");
}

#[test]
fn a_table_keeps_each_key_through_removals_and_regrowth() {
    let mut array = Array::new();
    let mut kept = std::collections::BTreeMap::new();
    for step in 0..2000i64 {
        // Keys that share their low bits end up in one chain.
        let number = (step * 7).rem_euclid(97) * 64;
        if step % 3 == 0 {
            array.remove(&Key::Word(number));
            kept.remove(&number);
        } else {
            array.insert(Key::Word(number), Mixed::Int(step));
            kept.insert(number, step);
        }
        assert_eq!(array.len(), kept.len());
    }
    for number in (0..97).map(|number| number * 64) {
        assert_eq!(array.get(&Key::Word(number)).map(|value| int(&value)), kept.get(&number).copied());
    }
    let copy = array.clone();
    array.remove(&Key::Word(64));
    assert_eq!(copy.len(), kept.len());
}

#[test]
fn a_sort_orders_values_as_php_compares_them() {
    let mut warn = |_: &str| {};
    let texts = [b"10".as_slice(), b"9", b"a10", b"a9"].map(Mixed::text);
    let mut array = Array::list(texts);
    sort(&mut array, SORT_REGULAR, &mut warn);
    assert_eq!(shown(&array), "0=9 1=10 2=a10 3=a9");
    sort(&mut array, SORT_NATURAL, &mut warn);
    assert_eq!(shown(&array), "0=9 1=10 2=a9 3=a10");
    rsort(&mut array, SORT_STRING, &mut warn);
    assert_eq!(shown(&array), "0=a9 1=a10 2=9 3=10");
    let mut keyed = mixed_keys();
    ksort(&mut keyed, SORT_STRING, &mut warn);
    assert_eq!(shown(&keyed), "10=a 11=1 n=2");
    let mut called = Array::list((0..40i64).map(|number| Mixed::Int((number * 17).rem_euclid(40))));
    usort(&mut called, &mut |args| Mixed::Int(int(&args[1]) - int(&args[0])));
    assert_eq!(called.first().map(|first| int(&first.1)), Some(39));
    assert_eq!(called.last().map(|last| int(&last.1)), Some(0));
}

#[test]
fn array_sum_adds_what_php_adds() {
    let mut warnings = Vec::new();
    let values = [Mixed::Int(1), Mixed::Null, Mixed::Bool(true), Mixed::text(b"2.5"), Mixed::text(b"a")];
    let sum = array_sum(&Array::list(values), &mut |warning| warnings.push(warning.to_owned()));
    assert!(matches!(sum, Mixed::Float(sum) if sum == 4.5));
    assert_eq!(warnings, ["array_sum(): Addition is not supported on type string"]);
}

#[test]
fn array_key_first_is_null_for_an_empty_array() {
    assert!(matches!(array_key_first(&Array::new()), Mixed::Null));
    assert!(matches!(array_key_first(&Array::list([Mixed::Int(5)])), Mixed::Int(0)));
}

#[test]
fn keys_and_intersections_answer_as_phps_do() {
    use sharp_runtime::array::array_column;
    use sharp_runtime::array::array_diff_assoc;
    use sharp_runtime::array::array_intersect;
    use sharp_runtime::array::array_key_last;
    use sharp_runtime::mixed::Array;
    use sharp_runtime::mixed::Mixed;
    use sharp_runtime::mixed::key_of;
    use sharp_runtime::value::Key;
    use sharp_runtime::value::Text;
    use sharp_runtime::var::var_export;

    let mut warnings = Vec::new();
    let mut warn = |warning: &str| warnings.push(warning.to_owned());
    let text = |value: &[u8]| Mixed::text(value);
    let export = |array: Array| var_export(&Mixed::Array(array), true);
    let list = |values: &[i64]| Array::list(values.iter().copied().map(Mixed::Int));

    let first = Array::list([text(b"1"), Mixed::Int(2), Mixed::Int(3), Mixed::Int(2)]);
    let kept = array_intersect(&first, &[list(&[1, 2]), list(&[2, 1])], &mut warn);
    assert_eq!(export(kept), Some(b"array (\n  0 => '1',\n  1 => 2,\n  3 => 2,\n)".to_vec()));
    let kept = array_diff_assoc(&list(&[1, 2]), &[Array::list([text(b"1"), Mixed::Int(3)])], &mut warn);
    assert_eq!(export(kept), Some(b"array (\n  1 => 2,\n)".to_vec()));
    assert!(matches!(array_key_last(&Array::new()), Mixed::Null));
    // Lists on both sides of the 64 values one word of bits holds, filtered to a list and to gaps.
    for size in [63, 64, 65, 130] {
        let all: Vec<i64> = (0..size).collect();
        let kept = array_intersect(&list(&all), &[list(&all[..3])], &mut warn);
        assert_eq!(export(kept), export(list(&all[..3])));
        let kept = array_intersect(&list(&all), &[list(&all[size as usize - 2..])], &mut warn);
        let expected = format!("array (\n  {0} => {0},\n  {1} => {1},\n)", size - 2, size - 1);
        assert_eq!(export(kept), Some(expected.into_bytes()));
    }

    let id = key_of(&Text::new(b"id".to_vec()));
    let name = key_of(&Text::new(b"n".to_vec()));
    let row = |entries: &[(&Key, Mixed)]| {
        let mut row = Array::new();
        for (key, value) in entries {
            row.insert((*key).clone(), value.clone());
        }
        Mixed::Array(row)
    };
    let rows = Array::list([
        row(&[(&id, Mixed::Int(1)), (&name, text(b"a"))]),
        row(&[(&id, Mixed::Int(2))]),
        Mixed::Int(5),
        row(&[(&id, text(b"x")), (&name, text(b"c"))]),
    ]);
    let column = array_column(&rows, Some(&name), Some(&id), &mut warn);
    assert_eq!(export(column), Some(b"array (\n  1 => 'a',\n  'x' => 'c',\n)".to_vec()));
    assert_eq!(warnings, Vec::<String>::new());
}

#[test]
fn range_counts_as_phps_does() {
    let mut warned = Vec::new();
    let mut counted = |start: Mixed, end: Mixed, step: Option<i64>| {
        let step = step.map(Mixed::Int);
        sharp_runtime::array::range(&start, &end, step.as_ref(), &mut |message| warned.push(message.to_owned()))
            .map(|array| sharp_runtime::var::var_export(&Mixed::Array(array), true).unwrap_or_default())
            .map(|written| String::from_utf8_lossy(&written).replace('\n', ""))
            .map_err(|error| error.0)
    };

    assert_eq!(counted(Mixed::Int(5), Mixed::Int(1), Some(2)), Ok("array (  0 => 5,  1 => 3,  2 => 1,)".to_owned()));
    assert_eq!(
        counted(Mixed::text(b"a"), Mixed::text(b"c"), None),
        Ok("array (  0 => 'a',  1 => 'b',  2 => 'c',)".to_owned())
    );
    assert_eq!(counted(Mixed::Float(1.0), Mixed::Int(2), None), Ok("array (  0 => 1.0,  1 => 2.0,)".to_owned()));
    assert_eq!(counted(Mixed::text(b""), Mixed::Int(0), None), Ok("array (  0 => 0,)".to_owned()));
    let refused = "range(): Argument #3 ($step) cannot be 0".to_owned();
    assert_eq!(counted(Mixed::Int(1), Mixed::Int(2), Some(0)), Err(refused));
    assert_eq!(warned, ["range(): Argument #1 ($start) must not be empty, casted to 0"]);
}

#[test]
fn arrays_nested_very_deep_compare_without_running_out_of_stack() {
    let nested = || {
        let mut array = Mixed::Array(Array::new());
        for _ in 0..50_000 {
            let mut outer = Array::new();
            outer.push(array);
            array = Mixed::Array(outer);
        }
        array
    };
    let (one, two) = (nested(), nested());

    assert!(one.identical(&two));
    assert!(one.equals(&two));
    // Dropping them runs once per level, more than a test's thread holds.
    std::mem::forget((one, two));
}

#[test]
fn array_product_multiplies_what_php_multiplies() {
    let mut warnings = Vec::new();
    let mut warn = |warning: &str| warnings.push(warning.to_owned());
    let values = [Mixed::Int(3), Mixed::Bool(true), Mixed::text(b"2.5"), Mixed::Array(Array::new())];
    assert!(matches!(array_product(&Array::list(values), &mut warn), Mixed::Float(product) if product == 7.5));
    assert!(matches!(array_product(&Array::new(), &mut warn), Mixed::Int(1)));
    assert!(matches!(array_product(&Array::list([Mixed::Int(i64::MAX), Mixed::Int(2)]), &mut warn), Mixed::Float(_)));
    assert_eq!(warnings, ["array_product(): Multiplication is not supported on type array"]);
}

/// The callback PHP's `strcasecmp` is.
fn caseless(given: &[Mixed]) -> Mixed {
    let [Mixed::String(one), Mixed::String(two)] = given else {
        return Mixed::Int(0);
    };
    Mixed::Int(sharp_runtime::string::strcasecmp(one, two))
}

fn texts(array: &Array) -> Vec<(Key, Vec<u8>)> {
    array.iter().map(|(key, value)| (key, sharp_runtime::mixed::text_of(&value, &mut |_| {}))).collect()
}

fn words(held: &[&str]) -> Array {
    Array::list(held.iter().map(|word| Mixed::text(word.as_bytes())))
}

#[test]
fn a_callback_says_which_entries_two_arrays_share() {
    let arrays = [words(&["b", "a", "c", "A"]), words(&["a", "d"])];
    let mut warn = |_: &str| {};
    let mut values = caseless;
    let compared = Compared { values: Some(&mut values), keys: None, warn: &mut warn };
    let left = array_udiff(Matched::Value, &arrays, compared);
    assert_eq!(texts(&left), [(Key::Word(0), b"b".to_vec()), (Key::Word(2), b"c".to_vec())]);

    let mut values = caseless;
    let compared = Compared { values: Some(&mut values), keys: None, warn: &mut warn };
    let shared = array_uintersect(Matched::Value, &arrays, compared);
    assert_eq!(texts(&shared), [(Key::Word(1), b"a".to_vec()), (Key::Word(3), b"A".to_vec())]);
}

#[test]
fn an_entry_is_shared_by_its_key_and_its_value() {
    let arrays = [words(&["a", "b", "c"]), words(&["A", "x", "C"])];
    let mut warn = |_: &str| {};
    let mut values = caseless;
    let compared = Compared { values: Some(&mut values), keys: None, warn: &mut warn };
    assert_eq!(texts(&array_udiff(Matched::Entry, &arrays, compared)), [(Key::Word(1), b"b".to_vec())]);

    let mut values = caseless;
    let both = array_udiff_assoc(&arrays[0], &arrays[1..], &mut values, true);
    assert_eq!(texts(&both), [(Key::Word(0), b"a".to_vec()), (Key::Word(2), b"c".to_vec())]);
}

#[test]
fn array_rand_picks_keys_in_their_order() {
    let array = words(&["a", "b", "c", "d", "e"]);
    for wanted in 2..=5 {
        let Ok(Mixed::Array(keys)) = array_rand(&array, wanted) else {
            panic!("a list of keys");
        };
        let keys: Vec<i64> = keys
            .iter()
            .map(|(_, key)| match key {
                Mixed::Int(key) => key,
                _ => -1,
            })
            .collect();
        assert_eq!(keys.len(), wanted as usize);
        assert!(keys.is_sorted_by(|one, next| one < next));
    }
    assert!(matches!(array_rand(&array, 1), Ok(Mixed::Int(0..5))));
    let mut keyed = words(&["a", "b", "c"]);
    keyed.insert(Key::Word(9), Mixed::Int(1));
    let Ok(Mixed::Array(every)) = array_rand(&keyed, 4) else {
        panic!("every key");
    };
    assert_eq!(every.len(), 4);
    assert!(matches!(every.last(), Some((_, Mixed::Int(9)))));
    assert!(matches!(array_rand(&array, 6), Err(ValueError(message)) if message.contains("Argument #2")));
}

/// Values sorted by a key keep their order where the keys are equal, for few of them and for many, and for keys that take
/// one digit and all of them.
#[test]
fn values_are_in_the_order_of_their_keys() {
    let mut seed = 1u64;
    let mut next = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);

        (seed ^ (seed >> 29)).cast_signed()
    };
    for count in [0, 1, 2, 40, 511, 512, 5000, 40_000] {
        for spread in [1, 7, 3000, 1 << 40, i64::MAX] {
            let keys: Vec<i64> = (0..count).map(|_| next() % spread).collect();
            let values: Vec<i64> = (0..count).collect();
            for descending in [false, true] {
                let mut expected = values.clone();
                expected.sort_by(|left, right| {
                    let [left, right] = [left, right].map(|place| keys[usize::try_from(*place).unwrap_or(0)]);

                    if descending { right.cmp(&left) } else { left.cmp(&right) }
                });
                let listed = |held: &[i64]| ManuallyDrop::new(List::new(held.to_vec()));
                let sorted = sharp_list_sorted_words_by_ints(listed(&values), listed(&keys), descending);
                assert_eq!(&*sorted, &*expected, "{count} values by {spread} keys");

                let floats: Vec<f64> = keys.iter().map(|key| (*key % (1 << 50)) as f64 / 8.0).collect();
                let mut expected = values.clone();
                expected.sort_by(|left, right| {
                    let [left, right] = [left, right].map(|place| floats[usize::try_from(*place).unwrap_or(0)]);
                    let order = left.partial_cmp(&right).unwrap_or(Ordering::Equal);

                    if descending { order.reverse() } else { order }
                });
                let floats = ManuallyDrop::new(List::new(floats));
                let sorted = sharp_list_sorted_words_by_floats(listed(&values), floats, descending);
                assert_eq!(&*sorted, &*expected, "{count} values by {spread} floats");
            }
        }
    }
}
