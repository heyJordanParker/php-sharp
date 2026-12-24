use sharp_runtime::console;

#[test]
fn an_output_buffer_keeps_what_is_written() {
    console::ob_start();
    console::sharp_console_write_int(12);
    console::ob_start();
    console::sharp_console_write_int(3);
    assert_eq!(console::ob_get_level(), 2);
    assert!(console::ob_end_flush(&mut |_| {}));
    assert_eq!(console::ob_get_contents(), Some(b"123".to_vec()));
    assert_eq!(console::ob_get_clean(), Some(b"123".to_vec()));
    assert_eq!(console::ob_get_level(), 0);
    assert_eq!(console::ob_get_contents(), None);
}
