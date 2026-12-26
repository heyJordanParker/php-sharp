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
        assert!(sharp_runtime::library::row(name.as_bytes()).is_some(), "{name}");
    }
}
