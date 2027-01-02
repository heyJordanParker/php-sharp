//! What a `string`'s functions give an ASCII text is what PHP's functions give the same bytes the long way.

use sharp_runtime::ascii;
use sharp_runtime::html;
use sharp_runtime::mbstring;
use sharp_runtime::string;
use sharp_runtime::value::Chars;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_text_join;

/// Every text of up to three of these, and longer ones, one past each count of bytes a processor reads at once.
fn texts() -> Vec<Vec<u8>> {
    let letters = b"aZz'. \t\0-9&<\x7F\x1F";
    let mut texts = vec![Vec::new()];
    for length in 0..3 {
        let longest: Vec<Vec<u8>> = texts.iter().filter(|text| text.len() == length).cloned().collect();
        texts.extend(
            longest.iter().flat_map(|text| letters.iter().map(move |&letter| [text.as_slice(), &[letter]].concat())),
        );
    }
    let mut state = 7usize;
    for length in [15, 16, 17, 31, 33, 64, 65, 200, 255, 256, 257, 700] {
        let next = || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);

            letters[state / 0x0001_0000 % letters.len()]
        };
        texts.push(std::iter::repeat_with(next).take(length).collect());
        texts.push(vec![b' '; length]);
        texts.push(vec![b'q'; length]);
    }

    texts
}

/// Texts of longer characters, some of them broken.
const LONGER: [&[u8]; 8] = [
    "é".as_bytes(),
    " é ".as_bytes(),
    "\u{A0}a\u{3000}".as_bytes(),
    "aÉ'Éa & <b>".as_bytes(),
    "ß".as_bytes(),
    b"a\xC3",
    b"\xFFa ",
    "日本 語 ".as_bytes(),
];

fn quiet<R>(function: impl FnOnce(&mut dyn FnMut(&str)) -> Result<R, mbstring::ValueError>) -> R {
    function(&mut |_| {}).unwrap_or_else(|error| panic!("{error:?}"))
}

/// The bytes of a text that says the truth about them.
fn read(text: &Text) -> &[u8] {
    assert_eq!((text.ascii(), text.utf8().is_some()), (text.is_ascii(), std::str::from_utf8(text).is_ok()), "{text:?}");

    text
}

#[test]
fn a_text_changes_its_case_as_the_tables_of_unicode_say() {
    for text in texts().iter().map(Vec::as_slice).chain(LONGER) {
        let held = Text::new(text.to_vec());
        for mode in (0..8).filter(|_| text.is_ascii()) {
            let changed = quiet(|warn| mbstring::mb_convert_case(text, mode, Some(b"UTF-8"), warn));
            let given = match mode & 3 {
                0 => ascii::cased(&held, true),
                2 => ascii::titled(&held),
                _ => ascii::cased(&held, false),
            };
            assert_eq!(read(&given), &*changed, "{text:?} in mode {mode}");
        }
        for upper in [true, false] {
            let Some(given) = ascii::first_cased(&held, upper) else {
                continue;
            };
            let changed = quiet(|warn| {
                if upper {
                    mbstring::mb_ucfirst(text, Some(b"UTF-8"), warn)
                } else {
                    mbstring::mb_lcfirst(text, Some(b"UTF-8"), warn)
                }
            });
            assert!(std::str::from_utf8(text).is_err() || *read(&given) == changed[..], "{text:?}");
        }
    }
}

/// An ASCII text in title case by the rule of each character, which PHP's own table decides for a longer text.
#[test]
fn a_word_goes_on_past_what_unicode_ignores_in_it() {
    // Every order of letters, blanks and ignored characters, a few of each after another.
    let mixed = (0..4000usize).map(|seed| {
        let bytes = b"abXYz Z'.-:@[`{^/0";
        let mut state = seed * 7919 + 1;
        let next = |_| {
            state = state * 75 % 0x1_0001;

            bytes[state % bytes.len()]
        };

        (0..seed % 41).map(next).collect::<Vec<u8>>()
    });
    for text in texts().into_iter().chain(mixed) {
        let longer = [text.as_slice(), "é".as_bytes()].concat();
        let changed =
            quiet(|warn| mbstring::mb_convert_case(longer.as_slice(), mbstring::MB_CASE_TITLE, Some(b"UTF-8"), warn));
        assert_eq!(*read(&ascii::titled(&Text::new(text.clone()))), changed[..text.len()], "{text:?}");
    }
}

#[test]
fn a_text_is_trimmed_and_padded_as_its_characters_are() {
    let sets: [Option<&[u8]>; 8] = [
        None,
        Some(b""),
        Some(b"a"),
        Some(b" \t"),
        Some(b"aZz'. "),
        Some("é ".as_bytes()),
        Some(b"a\xC3"),
        Some(b"\x7F\0"),
    ];
    for text in texts().iter().map(Vec::as_slice).chain(LONGER) {
        let held = Text::new(text.to_vec());
        for characters in sets {
            for (start, end) in [(true, true), (true, false), (false, true)] {
                let trimmed = quiet(|warn| match (start, end) {
                    (true, true) => mbstring::mb_trim(text, characters, None, warn),
                    (true, false) => mbstring::mb_ltrim(text, characters, None, warn),
                    _ => mbstring::mb_rtrim(text, characters, None, warn),
                });
                if let Some(given) = ascii::trimmed(&held, characters, start, end) {
                    assert_eq!(read(&given), &*trimmed, "{text:?} without {characters:?}");
                }
            }
        }
        for (pad, width) in [(" ", 5), ("ab", 20), ("-", -1), ("xyz", 300), ("é", 9), ("0", 3)] {
            for side in [0, 1] {
                let padded = quiet(|warn| mbstring::mb_str_pad(text, width, pad.as_bytes(), side, None, warn));
                if let Some(given) = ascii::padded(&held, width, &Text::new(pad.into()), side == 0) {
                    assert_eq!(read(&given), &*padded, "{text:?} to {width} with {pad}");
                }
            }
        }
    }
}

#[test]
fn a_text_is_escaped_for_html_and_read_back_as_php_does() {
    for text in texts().iter().map(Vec::as_slice).chain(LONGER) {
        // A name no fast path reads makes the whole text go the long way.
        let escaped = html::htmlspecialchars(text, 11, Some(b"UTF-8"), true, &mut |_| {});
        if std::str::from_utf8(text).is_ok() {
            assert_eq!(html::escaped(text), *escaped, "{text:?}");
        }
        let back = html::htmlspecialchars_decode(&escaped, 11);
        assert!(std::str::from_utf8(text).is_err() || *back == *text, "{text:?}");
    }
    for (written, read) in [
        ("&amp;lt; &amp", "&lt; &amp"),
        ("&#39;&#039;&#x27;&apos;", "'''&apos;"),
        ("&lt", "&lt"),
        ("a&gt;&&quot;&nbsp;", "a>&\"&nbsp;"),
        ("&&&amp;;", "&&&;"),
    ] {
        assert_eq!(*html::htmlspecialchars_decode(written.as_bytes(), 11), *read.as_bytes());
    }
}

#[test]
fn each_byte_is_two_digits_of_sixteen() {
    let every: Vec<u8> = (0..=255).collect();
    let written: Vec<String> = every.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(string::bin2hex(&every), written.concat().as_bytes());
    assert_eq!(string::bin2hex(b""), b"");
}

#[test]
fn a_text_made_of_others_knows_of_its_bytes_what_they_know() {
    let parts: [&[u8]; 6] = [b"abc", b"", "é".as_bytes(), b"\xC3", b"\xA9", &[b'x'; 300]];
    for asked in [false, true] {
        let held: Vec<Text> = parts.iter().map(|part| Text::new(part.to_vec())).collect();
        // A text that was asked what it is keeps the answer.
        assert!(!asked || held.iter().filter(|part| part.ascii()).count() == 3);
        for first in &held {
            for second in &held {
                for third in &held {
                    let joined = [first, second, third].map(Text::clone);
                    // SAFETY: the array holds its three texts.
                    let text = unsafe { sharp_text_join(joined.as_ptr(), joined.len()) };
                    assert_eq!(read(&text), [&**first, &**second, &**third].concat());
                    for from in [0, text.len() / 2] {
                        assert_eq!(read(&text.part(&text[from..])), &text[from..]);
                    }
                }
            }
        }
    }
}
