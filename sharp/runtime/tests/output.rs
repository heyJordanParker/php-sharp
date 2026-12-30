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

#[test]
fn a_line_of_input_comes_without_what_ends_it_until_the_input_ends() {
    let mut input: &[u8] = b"Ada\r\n\ntwo\r\r\nlast";

    let lines: Vec<_> = std::iter::from_fn(|| console::read_line(&mut input)).collect();

    assert_eq!(lines, [b"Ada".to_vec(), Vec::new(), b"two".to_vec(), b"last".to_vec()]);
}
