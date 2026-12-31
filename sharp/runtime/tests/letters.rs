//! The kind of each character, as `value/letters.bin` holds them, is the one PCRE gives it.

use std::mem::ManuallyDrop;

use sharp_runtime::pcre;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_text_kinds;

#[test]
fn each_character_is_of_the_kinds_its_pattern_finds() {
    let kinds = [
        (r"\p{Lu}", 0b1),
        (r"\p{Ll}", 0b10),
        (r"\p{L}", 0b11),
        (r"\p{Nd}", 0b100),
        (r"\p{L}\p{Nd}", 0b111),
        (r"\p{Z}\t\n\x{0B}\f\r\x{1C}-\x{1F}", 0b1000),
    ];
    let characters: Vec<char> = ('\0'..=char::MAX).collect();
    for (class, kinds) in kinds {
        for run in characters.chunks(4096) {
            let text: String = run.iter().collect();
            let pattern = format!("/[^{class}]+/u");
            let Ok((found, _)) = pcre::preg_replace(pattern.as_bytes(), b"", text.as_bytes(), -1, &mut |_| {}) else {
                panic!("the pattern of {class} reads any text");
            };
            let is_of = |character: &&char| {
                sharp_text_kinds(ManuallyDrop::new(Text::new(character.to_string().into_bytes())), kinds) == 1
            };
            let expected: String = run.iter().filter(is_of).collect();
            assert!(*found == *expected.as_bytes(), "{class} from {:?} on", run.first());
        }
    }
}

#[test]
fn a_text_that_is_no_utf8_is_of_no_kind_to_tell() {
    let kinds = |bytes: &[u8]| sharp_text_kinds(ManuallyDrop::new(Text::new(bytes.to_vec())), 0b11);
    assert_eq!(
        (kinds(b"a\xFF"), kinds(b"\xFF"), kinds("é".as_bytes()), kinds("é1".as_bytes()), kinds(b"")),
        (-1, -1, 1, 0, 0)
    );
}
