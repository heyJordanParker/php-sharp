use sharp_runtime::html::ENT_HTML5;
use sharp_runtime::html::ENT_NOQUOTES;
use sharp_runtime::html::ENT_QUOTES;
use sharp_runtime::html::ENT_SUBSTITUTE;
use sharp_runtime::html::escaped;
use sharp_runtime::html::html_entity_decode;
use sharp_runtime::html::htmlentities;
use sharp_runtime::html::htmlspecialchars;
use sharp_runtime::html::htmlspecialchars_decode;
use sharp_runtime::string::strip_tags;

#[test]
fn text_is_escaped_for_html_and_read_back() {
    let mut warn = |_: &str| {};
    let flags = ENT_QUOTES | ENT_SUBSTITUTE;
    let escaped = htmlspecialchars(b"<a href='x'>\"&amp;\"</a>\xFF", flags, None, true, &mut warn);
    assert_eq!(escaped.as_ref(), "&lt;a href=&#039;x&#039;&gt;&quot;&amp;amp;&quot;&lt;/a&gt;\u{FFFD}".as_bytes());
    assert_eq!(htmlspecialchars(b"&amp;<", flags, None, false, &mut warn).as_ref(), b"&amp;&lt;");
    assert_eq!(htmlspecialchars(b"'\"", ENT_NOQUOTES, None, true, &mut warn).as_ref(), b"'\"");
    assert_eq!(htmlspecialchars_decode(b"&lt;&#039;&eacute;", flags).as_ref(), b"<'&eacute;");
    let named = htmlentities("\u{E9} \u{2242}\u{338}".as_bytes(), flags | ENT_HTML5, None, true, &mut warn);
    assert_eq!(named.as_ref(), b"&eacute; &nesim;");
    assert_eq!(
        html_entity_decode(&named, flags | ENT_HTML5, None, &mut warn).as_ref(),
        "\u{E9} \u{2242}\u{338}".as_bytes()
    );
    assert_eq!(html_entity_decode(b"&eacute;", flags, Some(b"ISO-8859-1"), &mut warn).as_ref(), b"\xE9");
}

#[test]
fn an_unknown_charset_is_read_as_utf8_with_a_warning() {
    let mut warned = Vec::new();
    let mut warn = |message: &str| warned.push(message.to_owned());
    assert_eq!(htmlspecialchars(b"<", ENT_QUOTES, Some(b"klingon"), true, &mut warn).as_ref(), b"&lt;");
    assert_eq!(warned, ["htmlspecialchars(): Charset \"klingon\" is not supported, assuming UTF-8"]);
}

#[test]
fn tags_are_stripped_but_for_those_allowed() {
    let text = b"<p class='>'>one <b>two</b></p><!-- <b> --><?php echo '?>'; ?> 1 < 2";
    assert_eq!(strip_tags(text, None), b"one two 1 < 2");
    assert_eq!(strip_tags(text, Some(b"<B>")), b"one <b>two</b> 1 < 2");
}

#[test]
fn the_default_escape_is_htmlspecialchars() {
    let parts: [&[u8]; 12] = [
        b"a",
        b"&",
        b"<",
        b">",
        b"\"",
        b"'",
        b"\xC3\xA9",
        b"\xC3",
        b"\xE2\x82",
        b"\xF0\x9F\x98\x80",
        b"\xFF",
        b" text ",
    ];
    for number in 0..12_usize.pow(4) {
        let text = [1, 12, 144, 1728].map(|place| parts[number / place % 12]).concat();
        let expected = htmlspecialchars(&text, 11, None, true, &mut |_| {}).into_owned();

        assert_eq!(escaped(&text).unwrap_or_else(|| text.clone()), expected, "{text:?}");
    }
}
