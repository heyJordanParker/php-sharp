use sharp_runtime::ValueError;
use sharp_runtime::array::array_combine;
use sharp_runtime::array::array_fill_keys;
use sharp_runtime::array::array_flip;
use sharp_runtime::array::array_keys;
use sharp_runtime::array::array_merge;
use sharp_runtime::array::array_reverse;
use sharp_runtime::array::array_search;
use sharp_runtime::array::array_slice;
use sharp_runtime::array::array_values;
use sharp_runtime::array::implode;
use sharp_runtime::array::in_array;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::mixed::key_of;
use sharp_runtime::value::Key;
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
