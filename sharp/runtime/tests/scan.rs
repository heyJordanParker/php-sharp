use sharp_runtime::scan::Scanned;
use sharp_runtime::scan::fields;
use sharp_runtime::scan::scan;

#[test]
fn a_format_reads_each_field_in_turn() {
    let mut read = Vec::new();
    assert_eq!(fields(b"%i %[a-z] %u", 0), Ok(3));
    assert_eq!(scan(b"0x1f abc1 -11", b"%i %[a-z]%*d %u", |place, value| read.push((place, value))), Some(4));
    let large = Scanned::Text(b"18446744073709551605".to_vec());
    assert_eq!(read, [(0, Scanned::Int(31)), (1, Scanned::Text(b"abc".to_vec())), (2, large)]);
}

#[test]
fn a_text_that_ends_before_the_first_field_reads_nothing() {
    assert_eq!(scan(b"", b"%d", |_, _| {}), None);
    assert_eq!(scan(b"x", b"%d", |_, _| {}), Some(0));
}
