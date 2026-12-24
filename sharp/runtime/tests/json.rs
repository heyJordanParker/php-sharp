use sharp_runtime::json;
use sharp_runtime::json::JsonError;
use sharp_runtime::json::json_decode;
use sharp_runtime::json::json_encode;
use sharp_runtime::json::json_validate;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;

fn encode(value: &Mixed, flags: u32) -> String {
    match json_encode(value, flags, json::DEPTH) {
        Ok(text) => String::from_utf8_lossy(&text).into_owned(),
        Err(error) => error.message().to_owned(),
    }
}

/// The text `json` decodes to and encodes back as, with its float zeros kept, or the error.
fn again(text: &[u8]) -> Result<String, JsonError> {
    json_decode(text, json::DEPTH).map(|value| encode(&value, json::PRESERVE_ZERO_FRACTION))
}

#[test]
fn json_decode_answers_what_php_does() {
    let decoded: [(&str, &str); 13] = [
        ("null", "null"),
        (" true ", "true"),
        ("-0", "0"),
        ("-0.0", "-0.0"),
        ("1e2", "100.0"),
        ("1E+2", "100.0"),
        ("9223372036854775807", "9223372036854775807"),
        ("9223372036854775808", "9.223372036854776e+18"),
        (r#""a\n\u00e9\ud83d\ude00\/""#, r#""a\n\u00e9\ud83d\ude00\/""#),
        ("[1,[2,{}],[]]", "[1,[2,[]],[]]"),
        (r#"{"a":1,"5":2,"05":3,"a":4}"#, r#"{"a":4,"5":2,"05":3}"#),
        ("{}", "[]"),
        (r#""\u0000""#, r#""\u0000""#),
    ];
    for (text, expected) in decoded {
        assert_eq!(again(text.as_bytes()).as_deref(), Ok(expected), "{text}");
    }
}

#[test]
fn json_decode_names_the_error_php_does() {
    let errors: [(&[u8], JsonError); 21] = [
        (b"", JsonError::Syntax),
        (b"[1,]", JsonError::Syntax),
        (b"{\"a\"}", JsonError::Syntax),
        (b"01", JsonError::Syntax),
        (b"1.", JsonError::Syntax),
        (b".5", JsonError::Syntax),
        (b"TRUE", JsonError::Syntax),
        (b"\"\x01\"", JsonError::ControlCharacter),
        (b"\"\xff\"", JsonError::Utf8),
        (b"\"\\ud800\"", JsonError::Utf16),
        (b"\"\\udc00\"", JsonError::Utf16),
        (b"\"\\ud800\\u0041\"", JsonError::Utf16),
        (b"\"\\x\"", JsonError::Syntax),
        (b"\"abc", JsonError::ControlCharacter),
        (b"[\x01]", JsonError::ControlCharacter),
        (b"\xff", JsonError::Utf8),
        (b"{1:2}", JsonError::Syntax),
        (b"[1] x", JsonError::Syntax),
        (b"-", JsonError::Syntax),
        (b"nul", JsonError::Syntax),
        (b"[", JsonError::Syntax),
    ];
    for (text, error) in errors {
        assert_eq!(again(text), Err(error), "{}", String::from_utf8_lossy(text));
    }
}

#[test]
fn json_decode_and_json_encode_stop_past_their_depth() {
    let decodes = |text: &str, depth| json_decode(text.as_bytes(), depth).is_ok();
    assert!(!decodes("[1]", 1) && decodes("[1]", 2));
    assert!(!decodes("[[1]]", 2) && decodes("[[1]]", 3));
    let nested = Mixed::Array(Array::list([Mixed::Array(Array::new())]));
    assert_eq!(json_encode(&nested, 0, 1), Err(JsonError::Depth));
    assert_eq!(json_encode(&nested, 0, 2), Ok(b"[[]]".to_vec()));
}

#[test]
fn json_encode_writes_each_value_as_php_does() {
    let written = [
        (Mixed::Float(1.0), "1"),
        (Mixed::Float(0.1), "0.1"),
        (Mixed::Float(-0.0), "-0"),
        (Mixed::Float(1.0e25), "1.0e+25"),
        (Mixed::Float(1.5e-7), "1.5e-7"),
        (Mixed::Float(100.0), "100"),
    ];
    for (value, expected) in written {
        assert_eq!(encode(&value, 0), expected);
    }
    assert_eq!(encode(&Mixed::Float(100.0), json::PRESERVE_ZERO_FRACTION), "100.0");
    let text = Mixed::text("a/b\"c\\d<e>f&g'h\n\u{1}\u{1f} é \u{2028} 😀".as_bytes());
    assert_eq!(encode(&text, 0), r#""a\/b\"c\\d<e>f&g'h\n\u0001\u001f \u00e9 \u2028 \ud83d\ude00""#);
    let plain = json::UNESCAPED_SLASHES | json::UNESCAPED_UNICODE | json::UNESCAPED_LINE_TERMINATORS;
    assert_eq!(encode(&text, plain), "\"a/b\\\"c\\\\d<e>f&g'h\\n\\u0001\\u001f é \u{2028} 😀\"");
    assert_eq!(encode(&text, json::UNESCAPED_UNICODE), "\"a\\/b\\\"c\\\\d<e>f&g'h\\n\\u0001\\u001f é \\u2028 😀\"");
    let hex = json::HEX_TAG | json::HEX_AMP | json::HEX_APOS | json::HEX_QUOT;
    assert_eq!(
        encode(&text, hex),
        r#""a\/b\u0022c\\d\u003Ce\u003Ef\u0026g\u0027h\n\u0001\u001f \u00e9 \u2028 \ud83d\ude00""#
    );
}

#[test]
fn json_encode_writes_lists_objects_and_pretty_text_as_php_does() {
    let decoded = json_decode(br#"{"a":[],"b":[1,{"c":null}]}"#, json::DEPTH);
    assert_eq!(decoded.as_ref().err(), None);
    let value = decoded.unwrap_or(Mixed::Null);
    assert_eq!(encode(&value, json::FORCE_OBJECT), r#"{"a":{},"b":{"0":1,"1":{"c":null}}}"#);
    assert_eq!(
        encode(&value, json::PRETTY_PRINT),
        "{\n    \"a\": [],\n    \"b\": [\n        1,\n        {\n            \"c\": null\n        }\n    ]\n}"
    );
    assert_eq!(encode(&Mixed::Array(Array::new()), 0), "[]");
}

#[test]
fn json_encode_refuses_what_php_does() {
    let refused = [
        (Mixed::Float(f64::INFINITY), JsonError::InfOrNan),
        (Mixed::Float(f64::NAN), JsonError::InfOrNan),
        (Mixed::text(b"\xff"), JsonError::Utf8),
    ];
    for (value, error) in refused {
        assert_eq!(json_encode(&value, 0, json::DEPTH), Err(error));
    }
}

#[test]
fn json_validate_takes_what_json_decode_takes() {
    for valid in [r#"{"a":[1,2.5,"x\n",null]}"#, "12345678901234567890", r#""\ud83d\ude00""#] {
        assert!(json_validate(valid.as_bytes(), 512), "{valid}");
    }
    for invalid in ["", "{", "[1,]", r#"{"a" 1}"#, "tru", "1 2", "\"\u{1}\""] {
        assert!(!json_validate(invalid.as_bytes(), 512), "{invalid}");
    }
    assert!(!json_validate(b"[[1]]", 2) && json_validate(b"[[1]]", 3));
}
