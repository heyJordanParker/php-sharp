use sharp_runtime::html::ENT_HTML5;
use sharp_runtime::html::ENT_NOQUOTES;
use sharp_runtime::html::ENT_QUOTES;
use sharp_runtime::html::ENT_SUBSTITUTE;
use sharp_runtime::html::escape_onto;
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
fn text_is_escaped_in_one_pass_as_with_the_default_flags() {
    let parts: [&[u8]; 10] = [
        b"",
        b"a plain run of text",
        b"&",
        b"<",
        b">",
        b"\"",
        b"'",
        "\u{E9}\u{1F600}".as_bytes(),
        b"\xFF",
        b"\xF0\x9F",
    ];
    let mut warn = |_: &str| {};
    for first in parts {
        for second in parts {
            for third in parts {
                let text = [first, second, third, second].concat();
                let expected = htmlspecialchars(&text, ENT_QUOTES | ENT_SUBSTITUTE, None, true, &mut warn);
                let mut escaped = Vec::new();
                let given = if escape_onto(&text, &mut escaped) { &escaped } else { &text };
                assert_eq!(given, expected.as_ref(), "{text:?}");
            }
        }
    }
    let mut escaped = Vec::new();
    assert!(!escape_onto(b"nothing in this text stands for anything else", &mut escaped));
    assert!(escaped.is_empty());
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
