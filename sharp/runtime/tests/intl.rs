use sharp_runtime::grapheme;
use sharp_runtime::grapheme::Search;
use sharp_runtime::icu;
use sharp_runtime::icu::Form;

#[test]
fn a_text_is_put_in_the_form_asked_for() {
    let Some(icu) = icu::linked() else {
        panic!("this build links ICU");
    };
    let put = |form, text: &str| {
        let units = icu.utf16(text.as_bytes()).and_then(|units| icu.normalized(form, &units));

        units.and_then(|units| icu.utf8(&units)).ok().and_then(|held| String::from_utf8(held).ok())
    };

    assert_eq!(put(Form::Nfc, "e\u{301}").as_deref(), Some("\u{e9}"));
    assert_eq!(put(Form::Nfd, "\u{e9}\u{e9}").as_deref(), Some("e\u{301}e\u{301}"));
    assert_eq!(put(Form::NfkcCasefold, "\u{fb01}A").as_deref(), Some("fia"));
    assert_eq!(icu.utf16(b"\xff").err().map(|status| icu.error_name(status)).as_deref(), Some("U_INVALID_CHAR_FOUND"));
}

#[test]
fn each_name_that_links_icu_has_a_row() {
    for name in include_str!("../intl/names.txt").lines() {
        // A class of ext/intl has no row of its own, and the runtime declares it by name.
        assert!(name.starts_with("Intl") || sharp_runtime::library::row(name.as_bytes()).is_some(), "{name}");
    }
}

#[test]
fn graphemes_are_counted_found_and_cut_as_one() {
    let Some(icu) = icu::linked() else {
        panic!("this build links ICU");
    };
    let text = "a\u{e9}\u{1f468}\u{200d}\u{1f469}e\u{301}A".as_bytes();
    let how = Search { ignore_case: true, last: true, locale: b"" };

    assert_eq!(grapheme::strlen(icu, text).ok(), Some(5));
    assert_eq!(grapheme::position(icu, text, b"a", 0, how).ok(), Some(Some(4)));
    assert_eq!(grapheme::substr(icu, text, -2, Some(1)).ok().flatten(), Some("e\u{301}".as_bytes().to_vec()));
    assert_eq!(grapheme::str_split(icu, text, 4).ok().map(|pieces| pieces.len()), Some(2));
    assert_eq!(grapheme::levenshtein(icu, text, b"a", [1, 1, 1], b"").ok(), Some(4));
}
