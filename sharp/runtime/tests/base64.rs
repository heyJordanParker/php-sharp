use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sharp_runtime::base64::base64_decode;
use sharp_runtime::base64::base64_encode;

#[test]
fn base64_encode_pads_to_four() {
    for (data, encoded) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj"), ("\u{fb}\u{ff}", "w7vDvw==")] {
        assert_eq!(base64_encode(data.as_bytes()), encoded.as_bytes(), "{data}");
    }
}

#[test]
fn base64_decode_is_strict() {
    for (encoded, data) in [("YWI=", "ab"), ("YWI", "ab"), (" Y W\tI=\r\n", "ab"), ("YWJj", "abc")] {
        assert_eq!(base64_decode(encoded.as_bytes()).as_deref(), Some(data.as_bytes()), "{encoded}");
    }
    for encoded in ["Y", "YWI==", "YW=I", "YWJj=", "YWI===", "YW_j", "YWI\x0B"] {
        assert_eq!(base64_decode(encoded.as_bytes()), None, "{encoded}");
    }
}

#[test]
fn a_long_text_encodes_and_decodes_as_a_short_one() {
    let data: Vec<u8> = (0..=u8::MAX).chain((0..=u8::MAX).rev()).collect();
    for length in 0..data.len() {
        let encoded = STANDARD.encode(&data[..length]);
        assert_eq!(base64_encode(&data[..length]), encoded.as_bytes(), "{length}");
        assert_eq!(base64_decode(encoded.as_bytes()).as_deref(), Some(&data[..length]), "{length}");
    }
    let encoded = STANDARD.encode(&data[..150]).into_bytes();
    for at in 0..encoded.len() {
        for wrong in [b'_', 0xC1] {
            let mut text = encoded.clone();
            text[at] = wrong;
            assert_eq!(base64_decode(&text), None, "{at} {wrong}");
        }
    }
}
