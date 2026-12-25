use sharp_runtime::console;
use sharp_runtime::ini;
use sharp_runtime::names;

/// PHP 8.5 writes a warning so.
#[test]
fn a_warning_names_the_call_that_raises_it_where_warnings_are_asked_for() {
    console::ob_start();
    names::calling_at(b"page.php", 3, || {
        names::calling_at(b"page.php", 9, || names::warn("inner"));
        names::warn("outer");
    });
    let level = ini::error_reporting(Some(0));
    names::calling_at(b"page.php", 4, || names::warn("silenced"));
    assert_eq!(ini::error_reporting(Some(level)), 0);

    let written = console::ob_get_clean().unwrap_or_default();
    assert_eq!(
        String::from_utf8_lossy(&written),
        "\nWarning: inner in page.php on line 9\n\nWarning: outer in page.php on line 3\n"
    );
}
