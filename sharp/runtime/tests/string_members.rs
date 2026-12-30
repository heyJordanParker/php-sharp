//! Each function `Sharp.Text.StringMembers` calls through `global.` answers 70,000 random inputs, text that is not
//! valid UTF-8 among them, as PHP 8.5 does. `string_members.php` makes the same inputs and prints each table row.

use std::mem::ManuallyDrop;

use sha2::Digest;
use sha2::Sha256;
use sharp_runtime::array;
use sharp_runtime::builtin::sharp_text_is_each;
use sharp_runtime::csv;
use sharp_runtime::mbstring as mb;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::pcre;
use sharp_runtime::string;
use sharp_runtime::value::Text;

const CASES: usize = 70_000;

const FRAGMENTS: [&[u8]; 62] = [
    b"",
    b"a",
    b"b",
    b"A",
    b"Z",
    b" ",
    b"\t",
    b"\n",
    b"\r",
    b"\r\n",
    b"\0",
    b"\x0B",
    b"\x0C",
    b"\x1C",
    b",",
    b"\"",
    b".",
    b"-",
    b"_",
    b"1",
    b":",
    b"^",
    b"`",
    "ß".as_bytes(),
    "ẞ".as_bytes(),
    "İ".as_bytes(),
    "ı".as_bytes(),
    "Σ".as_bytes(),
    "ς".as_bytes(),
    "σ".as_bytes(),
    "ǅ".as_bytes(),
    "ǈ".as_bytes(),
    "ﬁ".as_bytes(),
    "é".as_bytes(),
    "É".as_bytes(),
    "e\u{301}".as_bytes(),
    "Å".as_bytes(),
    "A\u{30A}".as_bytes(),
    "한".as_bytes(),
    "世".as_bytes(),
    "界".as_bytes(),
    "😀".as_bytes(),
    "\u{A0}".as_bytes(),
    "\u{2003}".as_bytes(),
    "\u{3000}".as_bytes(),
    "\u{180E}".as_bytes(),
    "\u{85}".as_bytes(),
    "\u{2028}".as_bytes(),
    "\u{200B}".as_bytes(),
    "ΣΑΣ".as_bytes(),
    b"'",
    "\u{1E9B}".as_bytes(),
    "٣".as_bytes(),
    "Ⅻ".as_bytes(),
    b"\x80",
    b"\xC3",
    b"\xE4\xB8",
    b"\xFF",
    b"\xED\xA0\x80",
    b"\xC0\xAF",
    b"\xF4\x90\x80\x80",
    b"\xF0\x9F",
];

struct Inputs(u64);

impl Inputs {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = (self.0 * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;

        (self.0 >> 16) as usize % bound
    }

    fn fragments(&mut self, count: usize) -> Vec<u8> {
        let mut text = Vec::new();
        for _ in 0..count {
            if self.below(20) == 0 {
                text.push(self.below(256) as u8);
            } else {
                text.extend_from_slice(FRAGMENTS[self.below(FRAGMENTS.len())]);
            }
        }

        text
    }

    fn text(&mut self) -> Vec<u8> {
        let count = if self.below(8) == 0 { self.below(60) } else { self.below(8) };

        self.fragments(count)
    }

    fn part(&mut self, text: &[u8]) -> Vec<u8> {
        let length = text.len();
        match self.below(4) {
            0 => text[..self.below(length + 1)].to_vec(),
            1 => text[self.below(length + 1)..].to_vec(),
            2 => {
                let from = self.below(length + 1);
                let count = self.below(6);
                text[from..length.min(from + count)].to_vec()
            }
            _ => {
                let count = self.below(3);
                self.fragments(count)
            }
        }
    }

    fn around(&mut self, length: usize) -> i64 {
        self.below(2 * length + 7) as i64 - length as i64 - 3
    }
}

fn filled(text: Vec<u8>) -> Vec<u8> {
    if text.is_empty() { b",".to_vec() } else { text }
}

fn bytes(answer: &mut Vec<u8>, value: &[u8]) {
    answer.extend_from_slice(format!("s{}:", value.len()).as_bytes());
    answer.extend_from_slice(value);
}

fn int(answer: &mut Vec<u8>, value: i64) {
    answer.extend_from_slice(format!("i{value};").as_bytes());
}

fn flag(answer: &mut Vec<u8>, value: bool) {
    answer.extend_from_slice(if value { b"b1" } else { b"b0" });
}

fn list<'part>(answer: &mut Vec<u8>, parts: impl ExactSizeIterator<Item = &'part [u8]>) {
    answer.extend_from_slice(format!("a{}:", parts.len()).as_bytes());
    for part in parts {
        bytes(answer, part);
    }
}

fn thrown(answer: &mut Vec<u8>, message: &str) {
    answer.extend_from_slice(format!("E{message};").as_bytes());
}

fn quiet(message: &str) {
    panic!("{message}");
}

/// PHP's answer, written as `false` where the function answers `None`.
fn position(answer: &mut Vec<u8>, found: Result<Option<i64>, mb::ValueError>) {
    match found {
        Ok(Some(at)) => int(answer, at),
        Ok(None) => flag(answer, false),
        Err(error) => thrown(answer, &error.0),
    }
}

fn text(answer: &mut Vec<u8>, value: Result<Vec<u8>, mb::ValueError>) {
    match value {
        Ok(value) => bytes(answer, &value),
        Err(error) => thrown(answer, &error.0),
    }
}

/// One function's answer to the next input, as `string_members.php` writes it.
fn answer(name: &str, inputs: &mut Inputs, out: &mut Vec<u8>) {
    let subject = inputs.text();
    match name {
        "strlen" => int(out, string::strlen(&subject)),
        "substr" => {
            let from = inputs.around(subject.len());
            let count = (inputs.below(3) != 0).then(|| inputs.around(subject.len()));
            bytes(out, string::substr(&subject, from, count));
        }
        "str_contains" => flag(out, string::str_contains(&subject, &inputs.part(&subject))),
        "str_starts_with" => flag(out, string::str_starts_with(&subject, &inputs.part(&subject))),
        "str_ends_with" => flag(out, string::str_ends_with(&subject, &inputs.part(&subject))),
        "str_repeat" => match string::str_repeat(&subject, inputs.below(6) as i64) {
            Ok(repeated) => bytes(out, &repeated),
            Err(error) => thrown(out, error.0),
        },
        "str_replace" => {
            let old = filled(inputs.part(&subject));
            let count = inputs.below(3);
            let new = inputs.fragments(count);
            bytes(out, &string::str_replace(&[&old], &[&new], &subject));
        }
        "explode" => {
            let delimiter = filled(inputs.part(&subject));
            let limit = [i64::MAX, 1, 2, 3, 0, -1, -3][inputs.below(7)];
            match string::explode(&delimiter, &subject, limit) {
                Ok(parts) => list(out, parts.into_iter()),
                Err(error) => thrown(out, error.0),
            }
        }
        "mb_strlen" => match mb::mb_strlen(subject.as_slice(), None, &mut quiet) {
            Ok(length) => int(out, length),
            Err(error) => thrown(out, &error.0),
        },
        "mb_substr" => {
            let from = inputs.around(subject.len());
            let count = (inputs.below(3) != 0).then(|| inputs.around(subject.len()));
            text(out, mb::mb_substr(&subject, from, count, None, &mut quiet));
        }
        "mb_strpos" | "mb_strrpos" => {
            let needle = inputs.part(&subject);
            let offset = if inputs.below(2) == 0 {
                0
            } else {
                let length = mb::mb_strlen(subject.as_slice(), None, &mut quiet).unwrap_or_default();
                inputs.around(length as usize)
            };
            let search = if name == "mb_strpos" { mb::mb_strpos::<Vec<u8>> } else { mb::mb_strrpos::<Vec<u8>> };
            position(out, search(&subject, &needle, offset, None, &mut quiet));
        }
        "mb_convert_case" => {
            let mode = inputs.below(8) as i64;
            text(out, mb::mb_convert_case(&subject, mode, None, &mut quiet));
        }
        "mb_strtolower" => text(out, mb::mb_strtolower(&subject, None, &mut quiet)),
        "mb_strtoupper" => text(out, mb::mb_strtoupper(&subject, None, &mut quiet)),
        "mb_ucfirst" => text(out, mb::mb_ucfirst(&subject, None, &mut quiet)),
        "mb_lcfirst" => text(out, mb::mb_lcfirst(&subject, None, &mut quiet)),
        "mb_ord" => position(out, mb::mb_ord(&subject, None, &mut quiet)),
        "mb_str_split" => {
            let size = 1 + inputs.below(3) as i64;
            match mb::mb_str_split(&subject, size, None, &mut quiet) {
                Ok(parts) => {
                    out.extend_from_slice(format!("a{}:", parts.len()).as_bytes());
                    for (_, part) in parts.iter() {
                        match part {
                            Mixed::String(part) => bytes(out, &part),
                            other => panic!("{other:?} is no string"),
                        }
                    }
                }
                Err(error) => thrown(out, &error.0),
            }
        }
        "mb_str_pad" => {
            let width = inputs.below(30) as i64;
            let count = inputs.below(4);
            let pad = inputs.fragments(count);
            let side = inputs.below(3) as i64;
            text(out, mb::mb_str_pad(subject.as_slice(), width, &pad, side, None, &mut quiet));
        }
        "mb_trim" | "mb_ltrim" | "mb_rtrim" => {
            let characters = (inputs.below(2) != 0).then(|| inputs.text());
            let trim = match name {
                "mb_trim" => mb::mb_trim::<Vec<u8>>,
                "mb_ltrim" => mb::mb_ltrim::<Vec<u8>>,
                _ => mb::mb_rtrim::<Vec<u8>>,
            };
            text(out, trim(&subject, characters.as_deref(), None, &mut quiet));
        }
        "str_getcsv" => {
            let fields = csv::str_getcsv(&subject, b',', b'"', None);
            out.extend_from_slice(format!("a{}:", fields.len()).as_bytes());
            for field in fields {
                match field {
                    Some(field) => bytes(out, &field),
                    None => out.push(b'n'),
                }
            }
        }
        _ => panic!("no function {name}"),
    }
}

/// `implode` and `preg_split` and `preg_match` take their inputs in another order than a subject first.
fn joined_or_matched(name: &str, inputs: &mut Inputs, out: &mut Vec<u8>) {
    const CLASSES: [&str; 6] =
        [r"\p{L}", r"\p{Nd}", r"\p{L}\p{Nd}", r"\p{Z}\t\n\x{0B}\f\r\x{1C}-\x{1F}", r"\p{Lu}", r"\p{Ll}"];
    const CSV: &str = r#"/\A(?:"(?:[^"]|"")*"|[^",]*)(?:,(?:"(?:[^"]|"")*"|[^",]*))*\z/"#;
    match name {
        "implode" => {
            let count = inputs.below(3);
            let separator = inputs.fragments(count);
            let mut pieces = Array::new();
            for _ in 0..inputs.below(6) {
                pieces.push(Mixed::text(&inputs.text()));
            }
            bytes(out, &array::implode(&separator, &pieces, &mut quiet));
        }
        "preg_match" => {
            let subject = inputs.text();
            let class = inputs.below(CLASSES.len() + 1);
            let pattern = CLASSES.get(class).map_or_else(|| CSV.to_owned(), |class| format!(r"/\A[{class}]+\z/u"));
            match pcre::preg_match(pattern.as_bytes(), &subject, &mut quiet) {
                Ok(found) => int(out, i64::from(found.is_some())),
                Err(_) => flag(out, false),
            }
        }
        _ => {
            let subject = inputs.text();
            match pcre::preg_split(br"/\r\n|\n|\r/", &subject, &mut quiet) {
                Ok(parts) => list(out, parts.into_iter()),
                Err(_) => flag(out, false),
            }
        }
    }
}

/// Each function with what PHP 8.5.0 answers, in the order `string_members.php` seeds them.
const PHP: [(&str, &str); 27] = [
    ("strlen", "0f9a464c5f11839fcb4b8f9f7d8d671580e1272f2f1152b54765b955c03b3e5c"),
    ("substr", "b75d145f7eb9b5c038dc54b06a8a17ee275a9f783f659e65e7454a988769e1e6"),
    ("str_contains", "38440258fc1ff01c38acedc4e9564d2cbe0b626d81e9eae9dd1966bd6f910a0e"),
    ("str_starts_with", "822d622dd4fea8640e8f8e05fd826eb267ee3de1a6b9b5756b453563a05b6199"),
    ("str_ends_with", "709e7a80c68666bfa509a49eb158c022976819f96b6d70942575e3fe617b9f3d"),
    ("str_repeat", "41752a510a022401ce22bf660cdd2afcc8a16847cbaa9996221f55dc9c2ba2bf"),
    ("str_replace", "642902c6a07b6395392aabb5ea8a4ebbfe90a69a2b4fc834a8d4982d1aa57515"),
    ("explode", "e489b171094db0a200bafd57bce99afe3805b8f8ea3941ffaa4c5b2558f68a45"),
    ("implode", "a40b349dce6f0cab33fb0cb719987f282efd1ef8fd917438a4617596d95a80c5"),
    ("mb_strlen", "300ffdaa26465eef64e0b9bebbb58ef48afb404a22e8a31914c5a1b9158ee9aa"),
    ("mb_substr", "9301e172edf5f8ede77ade988f770d2dcefa8318209005c79c0d031af24bdf14"),
    ("mb_strpos", "6a2e69724bf2afc43dbb8de5128698fa8c0253d33f502b7ad18c5748fa8738cd"),
    ("mb_strrpos", "83a02c62503229ef0a443a27554df50796f20206fb81332422f674f884d7c339"),
    ("mb_convert_case", "f7577b16a1ae095a64f2a066e8a4be8188daf9a418a2c20503d42d9e544f22e6"),
    ("mb_strtolower", "ae760fd7bfdf9bb966b846ec9271d10ebbe58e7e1ac778803ce2ae07084310ce"),
    ("mb_strtoupper", "29182bad5e7997fcc6e9b225c2a0fe624baab4d1046fc1d41ad7856b2c334cf8"),
    ("mb_ucfirst", "b25361752446eb8cec636eff668363b339e4f59611843d8eb9fb8355787181d5"),
    ("mb_lcfirst", "f0a8701671752f2bebac01d0cc6dd0fb3b9ec25a2f239f9113d5205dc25db08c"),
    ("mb_ord", "99bde3d78199342d1355fefa40d0ac264b22d34ab6dc937178241592ed2f5076"),
    ("mb_str_split", "d9e95ed3cee842e5990ebe5915c324d5cf4a4cc0030f2d0760cec829f290bb89"),
    ("mb_str_pad", "f63195f638c6b647b9993e614664154dc0408f69b656c78bbbadba5bee0c5014"),
    ("mb_trim", "9dff082b20d8b716525857711b5c5e2db86eef39899733ea27b8a8930467c17e"),
    ("mb_ltrim", "ef79959f7236ff471a3e9813251520b4df93fac7908310cca4993fb1117f30c0"),
    ("mb_rtrim", "5f4bd53a2bd6bc9cc1315a7aaaaf93f6954b1cb2000336cda27dc0138042a918"),
    ("preg_match", "757507245f9379498cbef784a706a59ffcd49dccb9bfb0e2e4e750a217a15834"),
    ("preg_split", "9eac880f08736ff25eda86089e06e7add9163e0e6fcfaebf0e99288e7ca4ec70"),
    ("str_getcsv", "d3438d33316a5a3ee0afbdf347fb4b9d690fad156db96e9c67e6d1c41caff439"),
];

#[test]
fn every_function_the_string_methods_call_answers_as_php_does() {
    let mut wrong = Vec::new();
    for (at, (name, expected)) in PHP.iter().enumerate() {
        let mut inputs = Inputs(at as u64 + 1);
        let mut hash = Sha256::new();
        let mut out = Vec::new();
        for _ in 0..CASES {
            out.clear();
            if matches!(*name, "implode" | "preg_match" | "preg_split") {
                joined_or_matched(name, &mut inputs, &mut out);
            } else {
                answer(name, &mut inputs, &mut out);
            }
            hash.update(&out);
        }
        let found = crate::hex(hash.finalize());
        if found != *expected {
            wrong.push(*name);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

/// The letter tests answer each byte, and each fragment beside another, as the pattern of the class does.
#[test]
fn a_letter_test_answers_as_its_pattern() {
    let classes = [r"\p{L}", r"\p{Nd}", r"\p{L}\p{Nd}", r"\p{Lu}", r"\p{Ll}", r"\p{Z}\t\n\x{0B}\f\r\x{1C}-\x{1F}"];
    let bytes: Vec<Vec<u8>> = (0..=127).map(|byte| vec![byte]).collect();
    let pairs = FRAGMENTS.iter().flat_map(|one| FRAGMENTS.iter().map(|other| [*one, *other].concat()));
    let texts: Vec<Vec<u8>> = bytes.into_iter().chain(pairs).collect();
    for class in classes {
        let pattern = format!(r"/\A[{class}]+\z/u");
        for text in &texts {
            let expected = pcre::preg_match(pattern.as_bytes(), text, &mut |_| {}).ok().map(|found| found.is_some());
            let [read, class] = [text.as_slice(), class.as_bytes()].map(|held| ManuallyDrop::new(Text::copied(held)));
            let found = sharp_text_is_each(read, class);

            assert_eq!(found.there.then_some(found.value == 1), expected, "{pattern} of {text:?}");
        }
    }
}
