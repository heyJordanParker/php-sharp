//! What the functions of a wide `string` give with an index of its characters is what PHP's functions give the same
//! bytes, which have none.

use sharp_runtime::mbstring;
use sharp_runtime::value::Text;
use sharp_runtime::wide;

const UTF8: Option<&[u8]> = Some(b"UTF-8");

fn quiet<R>(run: impl FnOnce(&mut dyn FnMut(&str)) -> R) -> R {
    run(&mut |_| {})
}

/// Texts of characters of one to four bytes, short ones and some that get an index.
fn texts() -> Vec<String> {
    let letters = ["a", "é", "日", "🙂", "\n", "x\u{301}", "ab "];
    let mut state = 5usize;
    let mut next = |below: usize| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);

        (state >> 16) % below
    };
    let mut texts: Vec<String> = ["é", "aé", "日本", "🙂"].map(str::to_owned).to_vec();
    for length in [5, 31, 32, 33, 63, 64, 65, 120, 250, 400, 1000] {
        for alike in [false, true] {
            let first = next(letters.len());
            let mut text = "é".to_owned();
            for _ in 0..length {
                text.push_str(letters[if alike { first } else { next(letters.len()) }]);
            }
            texts.push(text);
        }
    }

    texts
}

#[test]
fn a_part_is_the_one_php_cuts() {
    for text in texts() {
        let held = Text::new(text.clone().into_bytes());
        let total = text.chars().count() as i64;
        assert_eq!([wide::length(&held), wide::length(&held)], [total as usize; 2]);
        let places = [0, 1, 2, 31, 32, 33, 64, total / 2, total - 33, total - 1, total, total + 1, i64::MAX];
        for start in places.into_iter().flat_map(|place| [place, place.saturating_neg()]) {
            for count in [0, 1, 2, 32, 33, 100, total, i64::MAX, -1, -32, -40, -total, -i64::MAX] {
                let Ok(cut) = quiet(|warn| mbstring::mb_substr(text.as_bytes(), start, Some(count), UTF8, warn)) else {
                    panic!("PHP cuts {start} and {count}");
                };
                assert_eq!(*wide::substr(&held, start, count), *cut, "{start}, {count} of {text:?}");
            }
        }
    }
}

#[test]
fn a_search_finds_what_php_finds() {
    for text in texts() {
        let held = Text::new(text.clone().into_bytes());
        let total = text.chars().count() as i64;
        let places = [0, 1, 2, 31, 32, 33, total / 2, total - 1, total, total + 1];
        for needle in ["", "a", "é", "日", "b \n", "🙂🙂", "\u{301}", "none of it"] {
            for offset in places.into_iter().flat_map(|place| [place, -place]) {
                let first = quiet(|warn| mbstring::mb_strpos(text.as_bytes(), needle.as_bytes(), offset, UTF8, warn));
                let last = quiet(|warn| mbstring::mb_strrpos(text.as_bytes(), needle.as_bytes(), offset, UTF8, warn));
                for (found, from_end) in [(first, false), (last, true)] {
                    let found = found.ok().flatten().map(|at| at as usize);
                    let given = wide::position(&held, needle.as_bytes(), offset, from_end);
                    assert_eq!(given, found, "{needle:?} from {offset} in {text:?}, the last: {from_end}");
                }
            }
        }
    }
}

#[test]
fn a_text_where_another_one_was_has_an_index_of_its_own() {
    // Each text is freed before the next one is made, mostly at the same place.
    let walk = |length: usize| {
        let wide = length % 90 + 1;
        let text = Text::new(["é".repeat(wide), "a".repeat(length)].concat().into_bytes());
        assert_eq!([0, 0].map(|_| wide::length(&text)), [wide + length; 2]);
        assert_eq!(*wide::substr(&text, wide as i64 - 1, 2), *"éa".as_bytes());
    };
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| (300..900).for_each(walk));
        }
    });
}
