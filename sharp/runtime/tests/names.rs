use sharp_runtime::console;
use sharp_runtime::ini;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Words;
use sharp_runtime::value::Reference;

/// PHP 8.5 writes a warning so.
#[test]
fn a_warning_names_the_call_that_raises_it_where_warnings_are_asked_for() {
    console::ob_start();
    names::calling_at(b"page.php", 3, b"", b"", || {
        names::calling_at(b"page.php", 9, b"", b"", || names::warn("inner"));
        names::warn("outer");
    });
    let level = ini::error_reporting(Some(0));
    names::calling_at(b"page.php", 4, b"", b"", || names::warn("silenced"));
    assert_eq!(ini::error_reporting(Some(level)), 0);

    let written = console::ob_get_clean().unwrap_or_default();
    assert_eq!(
        String::from_utf8_lossy(&written),
        "\nWarning: inner in page.php on line 9\n\nWarning: outer in page.php on line 3\n"
    );
}

#[test]
fn a_value_read_from_its_words_keeps_the_holders_it_had() {
    let object = Reference::instance(0, 0, 1);
    let held = Reference::instance(0, 0, 0);
    assert!(object.set_field(0, Mixed::Object(held.clone())).is_some());

    let words = Words::new(Mixed::Object(object.clone()));
    // SAFETY: `Words::new` made them, and nothing took their holder before.
    drop(unsafe { words.take() });
    drop(object.field(0));

    assert_eq!((object.holders(), held.holders()), (1, 2));
}
