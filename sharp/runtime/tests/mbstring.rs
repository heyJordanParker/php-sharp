use sharp_runtime::mbstring as mb;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Key;
use sharp_runtime::value::Text;

fn quiet(message: &str) {
    panic!("{message}");
}

#[test]
fn text_is_measured_and_cut_by_characters() {
    let text = "Héllo, 世界".as_bytes();
    assert_eq!(mb::mb_strlen(text, None, &mut quiet), Ok(9));
    assert_eq!(mb::mb_substr(text, -2, None, None, &mut quiet), Ok("世界".as_bytes().to_vec()));
    assert_eq!(mb::mb_substr(text, 1, Some(4), None, &mut quiet), Ok("éllo".as_bytes().to_vec()));
    assert_eq!(mb::mb_strwidth(text, None, &mut quiet), Ok(11));
    assert_eq!(mb::mb_strimwidth(text, 0, 8, b"...", None, &mut quiet), Ok("Héllo...".as_bytes().to_vec()));
    let cut = mb::mb_strimwidth(text, 0, 10, "…".as_bytes(), None, &mut quiet);
    assert_eq!(cut, Ok("Héllo, 世…".as_bytes().to_vec()));
    let parts = mb::mb_str_split("aé世".as_bytes(), 2, None, &mut quiet);
    assert!(matches!(parts, Ok(parts) if parts.len() == 2));
    let padded = mb::mb_str_pad("é".as_bytes(), 5, b"-=", 2, None, &mut quiet);
    assert_eq!(padded, Ok("-=é-=".as_bytes().to_vec()));
}

#[test]
fn a_text_that_keeps_whether_it_is_ascii_answers_as_its_bytes_do() {
    for text in ["", "a", "one two one", "öne two öne", "世界", "a\u{7f}", "a\u{80}"] {
        let held = Text::new(text.as_bytes().to_vec());
        let bytes = text.as_bytes();
        let length = mb::mb_strlen(&held, None, &mut quiet);
        assert_eq!(length, mb::mb_strlen(bytes, None, &mut quiet), "{text}");
        for needle in ["", "one", "ne", "界", "absent and longer than each text"] {
            for offset in -12..=12 {
                let search = needle.as_bytes();
                let found = mb::mb_strpos(&held, search, offset, None, &mut quiet);
                assert_eq!(found, mb::mb_strpos(bytes, search, offset, None, &mut quiet), "{text} {needle} {offset}");
            }
        }
        for (start, count) in [(0, 1), (1, 3), (-2, 1), (0, -1), (50, 2)] {
            let cut = mb::mb_substr(&held, start, Some(count), None, &mut quiet);
            assert_eq!(cut, mb::mb_substr(bytes, start, Some(count), None, &mut quiet), "{text} {start} {count}");
        }
    }
}

#[test]
fn case_and_search_follow_unicode() {
    let text = "Straße ΑΒΓ".as_bytes();
    assert_eq!(mb::mb_strtoupper(text, None, &mut quiet), Ok("STRASSE ΑΒΓ".as_bytes().to_vec()));
    assert_eq!(mb::mb_strtolower(text, None, &mut quiet), Ok("straße αβγ".as_bytes().to_vec()));
    assert_eq!(mb::mb_ucfirst("éa".as_bytes(), None, &mut quiet), Ok("Éa".as_bytes().to_vec()));
    assert_eq!(mb::mb_stripos(text, "αβ".as_bytes(), 0, None, &mut quiet), Ok(Some(7)));
    assert_eq!(mb::mb_strrpos(text, b"a", 0, None, &mut quiet), Ok(Some(3)));
    assert_eq!(mb::mb_trim("\u{3000} a \u{a0}".as_bytes(), None, None, &mut quiet), Ok(b"a".to_vec()));
}

#[test]
fn every_encoding_is_converted_by_libmbfl() {
    let sjis = [0x82, 0xA0, 0x82, 0xA2];
    assert_eq!(mb::mb_strlen(&sjis, Some(b"SJIS"), &mut quiet), Ok(2));
    assert_eq!(mb::mb_ord(&sjis, Some(b"sjis"), &mut quiet), Ok(Some(0x3042)));
    assert_eq!(mb::mb_chr(0x3042, Some(b"SJIS"), &mut quiet), Ok(Some(vec![0x82, 0xA0])));
    assert_eq!(mb::mb_scrub(b"a\xFFb", None, &mut quiet), Ok(b"a?b".to_vec().into()));
    assert_eq!(mb::mb_check_encoding(&Mixed::text(b"a\xFF"), None, &mut quiet), Ok(false));
}

#[test]
fn text_of_an_unknown_encoding_is_detected_and_converted() {
    let sjis = [0x82, 0xA0, 0x82, 0xA2];
    let order = Mixed::text(b"UTF-8, SJIS");
    assert_eq!(mb::mb_detect_encoding(&sjis, Some(&order), false, &mut quiet), Ok(Some(&b"SJIS"[..])));
    let converted = mb::mb_convert_encoding(&Mixed::text(&sjis), b"UTF-8", Some(&order), &mut quiet);
    assert!(matches!(converted, Ok(Some(Mixed::String(text))) if *text == *"あい".as_bytes()));
}

#[test]
fn a_wrong_argument_is_phps_value_error() {
    let unknown = mb::mb_strlen(b"a", Some(b"nope"), &mut quiet);
    let message = "mb_strlen(): Argument #2 ($encoding) must be a valid encoding, \"nope\" given";
    assert_eq!(unknown, Err(mb::ValueError(message.to_owned())));
}

#[test]
fn a_read_past_the_end_of_macjapanese_text_is_empty() {
    assert_eq!(mb::mb_substr(b"abc", 5, None, Some(b"SJIS-mac"), &mut quiet), Ok(Vec::new()));
}

#[test]
fn a_checked_string_answers_the_same_again_and_stays_the_same_key() {
    let valid = Text::new("é!".as_bytes().to_vec());
    let broken = Text::new(b"a\xFF".to_vec());
    let mut array = Array::new();
    array.insert(Key::Text(valid.clone()), Mixed::Int(1));
    for _ in 0..2 {
        assert_eq!(mb::mb_strlen(&valid, None, &mut |_| {}), Ok(2));
        assert_eq!(mb::mb_scrub(&broken, None, &mut |_| {}), Ok(b"a?".to_vec().into()));
    }
    assert!(array.get(&Key::Text(Text::new("é!".as_bytes().to_vec()))).is_some());
    array.insert(Key::Text(broken), Mixed::Int(2));
    assert!(array.get(&Key::Text(Text::new(b"a\xFF".to_vec()))).is_some());
}

#[test]
fn iconv_answers_as_on_glibc() {
    use sharp_runtime::iconv::Failed;
    use sharp_runtime::iconv::iconv;
    use sharp_runtime::iconv::iconv_substr;

    let converted = |to: &str, text: &str| iconv(b"UTF-8", to.as_bytes(), text.as_bytes());
    assert_eq!(converted("UTF-16", "a"), Ok(b"\xff\xfea\0".to_vec()));
    assert_eq!(converted("ASCII", "a\u{e9}"), Err(Failed::Illegal));
    assert_eq!(converted("ASCII//IGNORE", "a\u{e9}b"), Ok(b"ab".to_vec()));
    assert_eq!(converted("ASCII//TRANSLIT", "\u{e9}\u{df}\u{201c}\u{1f600}"), Ok(b"ess\"?".to_vec()));
    assert_eq!(iconv(b"UTF-8", b"UTF-8//IGNORE", b"\xc3\xc3\xc3\xb8aa"), Ok(b"\xc3\xb8aa".to_vec()));
    assert_eq!(iconv(b"UTF-8", b"UTF-8//IGNORE", b"aa\xc3"), Err(Failed::Incomplete));
    assert_eq!(converted("ASCII//TRANSLIT", "5\u{20ac}"), Ok(b"5EUR".to_vec()));
    assert_eq!(converted("nothing", "a"), Err(Failed::Encoding));
    assert_eq!(iconv_substr("h\u{e9}llo".as_bytes(), -4, Some(2), b"UTF-8"), Ok("\u{e9}l".as_bytes().to_vec()));
}
