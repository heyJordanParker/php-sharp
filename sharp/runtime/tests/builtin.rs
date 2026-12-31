use std::mem::ManuallyDrop;

use sharp_runtime::builtin::sharp_float_read;
use sharp_runtime::builtin::sharp_int_read;
use sharp_runtime::builtin::sharp_text_of_bytes;
use sharp_runtime::value::Text;

#[test]
fn bytes_that_are_no_utf8_become_one_replacement_each_maximal_subpart() {
    let bytes = ManuallyDrop::new(Text::new(b"a\xE2\x82b\xFF\xFF".to_vec()));

    assert_eq!(&*sharp_text_of_bytes(bytes), "a\u{FFFD}b\u{FFFD}\u{FFFD}".as_bytes());
}

#[test]
fn an_int_is_read_as_rust_reads_it() {
    let texts = [
        "0",
        "7",
        "-7",
        "+7",
        "42",
        "1234567",
        "-1234567",
        "12345678",
        "-12345678",
        "123456789",
        "0000000001",
        "999999999999999999",
        "-999999999999999999",
        "9223372036854775807",
        "-9223372036854775808",
        "9223372036854775808",
        "",
        "-",
        "+",
        "--1",
        "1-",
        "1 ",
        " 1",
        "12a4",
        "1234567:",
        "/2345678",
        "12345678901234567x",
        "x2345678901234567",
        "1234567é",
        "١",
    ];
    let long = Text::new(vec![b'-'; 64]);
    for text in texts {
        let expected = text.parse::<i64>().ok();
        // A part of a longer text ends in no zeros of its own.
        let part = Text::new([&*long, text.as_bytes(), b"99999999"].concat()).view(64..64 + text.len());
        for held in [Text::new(text.as_bytes().to_vec()), part] {
            let read = sharp_int_read(ManuallyDrop::new(held), 10);
            assert_eq!(read.there.then_some(read.int), expected, "{text}");
        }
    }
}

#[test]
fn a_float_is_read_as_rust_reads_it() {
    let texts = [
        "0",
        "-0",
        "0.0",
        "-0.0",
        "1",
        "1.5",
        "-2.25",
        "+3.125",
        ".5",
        "-.5",
        "0.1",
        "0.3",
        "123.456",
        "9007199254740992",
        "9007199254740993",
        "900719925474099.3",
        "0.000000000000000001",
        "1234567890123456789",
        "3.141592653589793238",
        "99999999999999999.9",
        "1e5",
        "1.5E-3",
        "2.5e+10",
        "1e308",
        "0.1234567890123456",
        "4503599627370497.5",
    ];
    for text in texts {
        let read = sharp_float_read(ManuallyDrop::new(Text::new(text.as_bytes().to_vec())));
        assert_eq!(Ok(read.to_bits()), text.parse::<f64>().map(f64::to_bits), "{text}");
    }
    for text in ["", "-", ".", "1.", "-.", "1..2", "1.2.3", "a", "1a", " 1", "1e", "e5", "1e999", "inf", "NaN"] {
        assert!(sharp_float_read(ManuallyDrop::new(Text::new(text.as_bytes().to_vec()))).is_nan(), "{text}");
    }
}
