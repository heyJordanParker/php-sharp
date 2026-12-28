use std::ffi::c_void;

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

/// A call reads a name from the root and in any case, and keeps no copy of one of 64 bytes or fewer.
#[test]
fn a_function_is_called_by_its_name_in_any_case_and_from_the_root() {
    unsafe extern "C" fn count(_: *const c_void, _: *const Words, count: usize) -> Words {
        Words::new(Mixed::Int(count as i64))
    }
    for length in [1, 63, 64, 65, 200] {
        let name = "a".repeat(length);
        names::declare_function(name.as_bytes(), count, std::ptr::null());
        let written = format!("\\{}", name.to_uppercase());

        let answered = names::call_function(written.as_bytes(), &[Words::new(Mixed::Null)]);

        // SAFETY: the function gave one holder.
        assert!(matches!(unsafe { answered.take() }, Mixed::Int(1)));
    }
}

#[test]
fn phps_own_interfaces_are_declared() {
    assert!(names::is_interface(b"Countable"));
    assert!(names::is_interface(b"traversable"));
    assert!(!names::is_interface(b"Nope"));
}

#[test]
fn a_php_sharp_method_is_found_in_its_own_case_alone() {
    unsafe extern "C" fn nothing(_: *const c_void, _: *const Words, _: usize) -> Words {
        Words::new(Mixed::Null)
    }
    // A PHP# class is declared with dots, and a plain PHP one without.
    for class in [b"App.Held".as_slice(), b"held_by_plain_php"] {
        names::declare_method(class, b"twice", nothing, std::ptr::null(), names::Visibility::Public, class, true);
    }

    assert!(names::has_method(b"App.Held", b"twice"));
    assert!(!names::has_method(b"App.Held", b"TWICE"));
    assert!(names::has_method(b"held_by_plain_php", b"TWICE"));
}
