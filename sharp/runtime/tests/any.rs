use sharp_runtime::any::boxed;
use sharp_runtime::json;
use sharp_runtime::json::json_encode;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;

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
fn a_list_of_lists_of_strings_keeps_its_nesting() {
    let inner = List::new(vec![Text::new(b"a".to_vec())]);

    assert_eq!(encoded(&List::new(vec![inner]), b"LLs"), r#"[["a"]]"#);
}
