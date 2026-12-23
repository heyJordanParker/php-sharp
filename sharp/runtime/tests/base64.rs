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
