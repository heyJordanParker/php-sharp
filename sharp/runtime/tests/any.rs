use std::mem::ManuallyDrop;

use sharp_runtime::any::boxed;
use sharp_runtime::json;
use sharp_runtime::json::json_encode;
use sharp_runtime::value::Key;
use sharp_runtime::value::Keyed;
use sharp_runtime::value::List;
use sharp_runtime::value::Slot;
use sharp_runtime::value::Text;

/// The slot that holds a collection, which takes it, as a compiled `Map` holds its values.
fn slot<T>(value: T) -> Slot {
    let value = ManuallyDrop::new(value);
    // SAFETY: each collection is one pointer.
    let word = unsafe { std::mem::transmute_copy::<T, u64>(&value) };

    [word, 0]
}

/// What `json_encode` writes for the collection `value` holds, once it is a value of any type.
fn encoded<T>(value: &T, shape: &[u8]) -> String {
    // SAFETY: each test gives a value of its shape.
    let held = unsafe { boxed(std::ptr::from_ref(value).cast(), shape) };

    match json_encode(&held, 0, json::DEPTH) {
        Ok(text) => String::from_utf8_lossy(&text).into_owned(),
        Err(error) => error.message().to_owned(),
    }
}

#[test]
fn a_list_put_into_an_any_is_a_php_list() {
    assert_eq!(encoded(&List::new(vec![1i64, 2, 3]), b"Li"), "[1,2,3]");
}

#[test]
fn a_map_stays_an_object_and_a_set_a_list() {
    let mut digits = Keyed::new(false);
    digits.put(Key::Text(Text::new(b"5".to_vec())), [1, 0]);
    let mut numbered = Keyed::new(false);
    numbered.put(Key::Word(0), [1, 0]);
    let mut tags = Keyed::new(false);
    tags.put(Key::Text(Text::new(b"a".to_vec())), [0, 0]);

    assert_eq!(encoded(&Keyed::new(false), b"Msi"), "{}");
    assert_eq!(encoded(&digits, b"Msi"), r#"{"5":1}"#);
    assert_eq!(encoded(&numbered, b"Mii"), r#"{"0":1}"#);
    assert_eq!(encoded(&tags, b"Ss"), r#"["a"]"#);
}

#[test]
fn an_empty_map_and_an_empty_list_keep_their_kind_inside_a_map() {
    let mut maps = Keyed::new(true);
    maps.put(Key::Text(Text::new(b"none".to_vec())), slot(Keyed::new(false)));
    let mut lists = Keyed::new(true);
    lists.put(Key::Text(Text::new(b"empty".to_vec())), slot(List::<i64>::new(Vec::new())));

    assert_eq!(encoded(&List::<i64>::new(Vec::new()), b"Li"), "[]");
    assert_eq!(encoded(&maps, b"MsMsi"), r#"{"none":{}}"#);
    assert_eq!(encoded(&lists, b"MsLi"), r#"{"empty":[]}"#);
}

#[test]
fn a_list_of_lists_of_strings_keeps_its_nesting() {
    let inner = List::new(vec![Text::new(b"a".to_vec())]);

    assert_eq!(encoded(&List::new(vec![inner]), b"LLs"), r#"[["a"]]"#);
}
