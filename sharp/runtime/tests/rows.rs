//! `rows.txt` is what the compiler knows of the library's table, so it names each row as the table holds it.

use sharp_runtime::library;

#[test]
fn rows_txt_lists_the_library_s_rows() {
    assert_eq!(include_str!("../rows.txt"), library::row_table(), "write the table into sharp/runtime/rows.txt");
}
