use sharp_runtime::functions::sharp_extracted;
use sharp_runtime::functions::sharp_scope_put;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::mixed::key_of;
use sharp_runtime::value::Text;

fn text(bytes: &[u8]) -> Text {
    Text::new(bytes.to_vec())
}

fn array(names: &[&[u8]]) -> Array {
    let mut array = Array::new();
    for name in names {
        array.insert(key_of(&text(name)), Mixed::Int(1));
    }

    array
}

#[test]
fn extract_writes_only_the_names_a_variable_can_have() {
    let data = array(&[b"title", b"_a1", b"1a", b"a-b", b"this", b"7"]);

    let written = sharp_extracted(data, array(&[b"title"]), false);

    assert_eq!(written.len(), 2);
}

#[test]
fn extract_with_skip_leaves_a_name_the_scope_has() {
    let data = array(&[b"title", b"body"]);

    let written = sharp_extracted(data, array(&[b"title"]), true);

    assert_eq!(written.len(), 1);
}

#[test]
fn a_variable_no_path_set_stays_out_of_the_scope() {
    let [word, tag] = Mixed::Null.into_slot();

    let held = sharp_scope_put(array(&[b"title"]), text(b"other"), word, tag);

    assert_eq!(held.len(), 1);
}
