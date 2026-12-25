//! `normalizer_normalize` answers Unicode's own conformance test, and 70,000 random inputs of the characters Unicode 16
//! assigns as PHP 8.5 does. `normalizer.php` makes the same inputs and prints the digest.

use sha2::Digest;
use sha2::Sha256;
use sharp_runtime::ValueError;
use sharp_runtime::normalizer::FORM_C;
use sharp_runtime::normalizer::FORM_D;
use sharp_runtime::normalizer::FORM_KC;
use sharp_runtime::normalizer::FORM_KD;
use sharp_runtime::normalizer::normalizer_normalize;

/// What PHP 8.5.0 answers.
const PHP: &str = "9f238521e88983335ad5a3793fb73458cc700ed9f1423815bbafd4e92b6c7f5f";

/// Unicode's `NormalizationTest.txt`, of the version `unicode-normalization` holds.
#[expect(clippy::large_include_file, reason = "Unicode's whole conformance file is the test")]
const CONFORMANCE: &str = include_str!("data/NormalizationTest.txt");

fn normalized(text: &str, form: i64) -> String {
    let answer = normalizer_normalize(text.as_bytes(), form).ok().flatten().unwrap_or_default();

    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn every_line_of_unicodes_conformance_test_holds() {
    let mut lines = 0;
    let mut wrong = Vec::new();
    for line in CONFORMANCE.lines().filter(|line| !line.is_empty() && !line.starts_with(['#', '@'])) {
        let columns: Vec<String> = line
            .split(';')
            .take(5)
            .map(|column| {
                column.split(' ').filter_map(|hex| char::from_u32(u32::from_str_radix(hex, 16).ok()?)).collect()
            })
            .collect();
        let [source, composed, decomposed, folded, spread] = columns.as_slice() else {
            panic!("{line} holds no five columns");
        };
        let holds = [source, composed, decomposed].iter().all(|text| normalized(text, FORM_C) == *composed)
            && [folded, spread].iter().all(|text| normalized(text, FORM_C) == *folded)
            && [source, composed, decomposed].iter().all(|text| normalized(text, FORM_D) == *decomposed)
            && [folded, spread].iter().all(|text| normalized(text, FORM_D) == *spread)
            && columns.iter().all(|text| normalized(text, FORM_KC) == *folded)
            && columns.iter().all(|text| normalized(text, FORM_KD) == *spread);
        if !holds {
            wrong.push(line);
        }
        lines += 1;
    }
    assert!(lines > 19_000, "{lines} lines");
    assert_eq!(wrong, Vec::<&str>::new());
}

/// The characters of one kind that `normalizer_characters.txt` lists.
fn pool(kind: &str) -> Vec<char> {
    include_str!("normalizer_characters.txt")
        .lines()
        .filter_map(|line| line.strip_prefix(kind))
        .flat_map(|range| {
            let mut ends = range.split_whitespace().map(|hex| u32::from_str_radix(hex, 16).unwrap_or_default());
            let from = ends.next().unwrap_or_default();

            (from..=ends.next().unwrap_or(from)).filter_map(char::from_u32)
        })
        .collect()
}

#[test]
fn random_text_is_normalized_as_php_does() {
    const PLAIN: [&[u8]; 14] = [
        b"a",
        b"e",
        b"o",
        b"A",
        b" ",
        b".",
        b"1",
        "世".as_bytes(),
        "😀".as_bytes(),
        b"\x80",
        b"\xC3",
        b"\xED\xA0\x80",
        b"\xC0\xAF",
        b"\xF4\x90\x80\x80",
    ];
    let (marks, others) = (pool("mark "), pool("other "));
    let mut state = 1u64;
    let mut below = |bound: usize| {
        state = (state * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;

        (state >> 16) as usize % bound
    };
    let mut hash = Sha256::new();
    for _ in 0..70_000 {
        let mut text = Vec::new();
        for _ in 0..below(12) {
            let kind = below(20);
            let drawn = match kind {
                0..8 => Some(marks[below(marks.len())]),
                8..14 => Some(others[below(others.len())]),
                _ => None,
            };
            match drawn {
                Some(character) => text.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes()),
                None if kind == 14 && below(4) == 0 => text.extend_from_slice(PLAIN[9 + below(5)]),
                None => text.extend_from_slice(PLAIN[below(9)]),
            }
        }
        for form in [FORM_D, FORM_KD, FORM_C, FORM_KC] {
            match normalizer_normalize(&text, form) {
                Ok(Some(answer)) => {
                    hash.update(format!("s{}:", answer.len()));
                    hash.update(&answer);
                }
                other => {
                    assert!(matches!(other, Ok(None)), "{other:?}");
                    hash.update("b0");
                }
            }
        }
    }
    let found = crate::hex(hash.finalize());
    assert_eq!(found, PHP);
}

#[test]
fn a_form_that_is_none_is_phps_value_error() {
    let message = "normalizer_normalize(): Argument #2 ($form) must be a a valid normalization form";
    assert_eq!(normalizer_normalize(b"a", 3).map(drop), Err(ValueError(message)));
}
