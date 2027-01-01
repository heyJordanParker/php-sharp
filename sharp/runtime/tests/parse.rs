use std::mem::ManuallyDrop;

use sharp_runtime::json::json_decode;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::parse::parse;
use sharp_runtime::value::Key;
use sharp_runtime::value::Text;

/// Each path that doesn't fit the shape, with its problem.
fn problems(value: &Mixed, shape: &[u8]) -> Vec<(String, String)> {
    let Err(found) = parse(value, shape) else { return Vec::new() };
    found
        .iter()
        .map(|(key, slot)| {
            let path = match &*key {
                Key::Text(text) => String::from_utf8_lossy(text).into_owned(),
                Key::Word(word) => word.to_string(),
                Key::Object(_) => unreachable!("an array of PHP values has no key that is an object"),
            };
            // SAFETY: a problem is a `string`.
            let problem = unsafe { std::mem::transmute_copy::<u64, ManuallyDrop<Text>>(&slot[0]) };
            (path, String::from_utf8_lossy(&problem).into_owned())
        })
        .collect()
}

fn list(values: impl IntoIterator<Item = Mixed>) -> Mixed {
    Mixed::Array(Array::list(values))
}

#[test]
fn each_element_that_does_not_fit_is_a_problem_at_its_place() {
    let value = list([Mixed::Int(1), Mixed::text(b"two"), Mixed::Null]);

    assert_eq!(
        problems(&value, b"Li"),
        [
            ("[1]".to_owned(), "expected int, got string 'two'".to_owned()),
            ("[2]".to_owned(), "expected int, got null".to_owned()),
        ]
    );
}

#[test]
fn a_value_that_is_no_collection_is_a_problem_of_the_whole() {
    assert_eq!(problems(&Mixed::Int(5), b"?Li"), [(String::new(), "expected List<int>?, got int 5".to_owned())]);
}

#[test]
fn a_map_of_lists_reads_each_entry_under_its_key() {
    let value = list([list([Mixed::Bool(true)])]);

    assert_eq!(problems(&value, b"MsLf"), [("[\"0\"][0]".to_owned(), "expected float, got bool true".to_owned())]);
}

#[test]
fn a_map_of_int_keys_reads_a_list_under_its_places() {
    let value = list([Mixed::text(b"a")]);

    assert_eq!(problems(&value, b"Mis"), []);
    assert_eq!(problems(&value, b"Mib"), [("[0]".to_owned(), "expected bool, got string 'a'".to_owned())]);
}

#[test]
fn each_key_that_is_no_int_is_a_problem_at_its_entry() {
    let value = json_decode(br#"{"x": 3, "01": "a"}"#, 512).unwrap_or(Mixed::Null);

    assert_eq!(
        problems(&value, b"Mii"),
        [
            (r#"["x"]"#.to_owned(), "key expected int, got string 'x'".to_owned()),
            (r#"["01"]"#.to_owned(), "expected int, got string 'a'".to_owned()),
        ]
    );
}

#[test]
fn what_fits_has_no_problem() {
    let value = list([Mixed::text(b"a"), Mixed::text(b"a")]);

    assert_eq!(problems(&value, b"Ss"), []);
}
