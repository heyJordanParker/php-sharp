use std::io::Write;

use sharp_runtime::console;

#[test]
fn an_output_buffer_keeps_what_is_written() {
    console::ob_start();
    console::write(|output| output.write_all(b"12"));
    console::ob_start();
    console::write(|output| output.write_all(b"3"));
    assert_eq!(console::ob_get_level(), 2);
    assert!(console::ob_end_flush(&mut |_| {}));
    assert_eq!(console::ob_get_contents(), Some(b"123".to_vec()));
    assert_eq!(console::ob_get_clean(), Some(b"123".to_vec()));
    assert_eq!(console::ob_get_level(), 0);
    assert_eq!(console::ob_get_contents(), None);
}

#[test]
fn a_line_is_its_parts_and_a_newline() {
    let part = |text: &'static [u8]| [text.as_ptr().expose_provenance() as u64, text.len() as u64];
    let number = |value: i64| [value.cast_unsigned(), u64::MAX];
    let long: &[u8] = &[b'x'; 2000];
    let long: &'static [u8] = Vec::leak(long.to_vec());
    let said = |parts: &[[u64; 2]]| {
        console::ob_start();
        // SAFETY: each part is a text that stays, or a number.
        unsafe { console::sharp_console_write_line(parts.as_ptr(), parts.len()) };

        console::ob_get_clean()
    };

    assert_eq!(said(&[]), Some(b"\n".to_vec()));
    assert_eq!(
        said(&[part(b"at "), number(-120), part(b""), number(i64::MIN)]),
        Some(b"at -120-9223372036854775808\n".to_vec())
    );
    assert_eq!(said(&[part(long), number(7)]), Some([long, b"7\n"].concat()));
}

#[test]
fn a_line_of_input_comes_without_what_ends_it_until_the_input_ends() {
    let mut input: &[u8] = b"Ada\r\n\ntwo\r\r\nlast";

    let lines: Vec<_> = std::iter::from_fn(|| console::read_line(&mut input)).collect();

    assert_eq!(lines, [b"Ada".to_vec(), Vec::new(), b"two".to_vec(), b"last".to_vec()]);
}
