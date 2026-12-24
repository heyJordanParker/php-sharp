use std::mem::ManuallyDrop;

use sharp_runtime::builtin::sharp_text_of_bytes;
use sharp_runtime::value::Text;

#[test]
fn bytes_that_are_no_utf8_become_one_replacement_each_maximal_subpart() {
    let bytes = ManuallyDrop::new(Text::new(b"a\xE2\x82b\xFF\xFF".to_vec()));

    assert_eq!(&*sharp_text_of_bytes(bytes), "a\u{FFFD}b\u{FFFD}\u{FFFD}".as_bytes());
}
