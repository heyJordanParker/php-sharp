//! `strtr`, `crc32`, `trim`, `bccomp`, `strval`, `implode` and
//! `filter_var`'s hostname check answer 70,000 random inputs, long enough for their vector paths where they have one, as PHP 8.5 does.
//! `byte_loops.php` makes the same inputs and prints each digest.

use sha2::Digest;
use sha2::Sha256;
use sharp_runtime::Scalar;
use sharp_runtime::bcmath;
use sharp_runtime::filter;
use sharp_runtime::number;
use sharp_runtime::string;

const PHP: [(&str, &str); 7] = [
    ("strtr", "6974ab6e98dac0d3542aaed684914d32ab07b3124d0167a9576d7e5c47331d6b"),
    ("crc32", "4e9d0ff04df79a0689e098e5f839f33a7c07e7dd0b6145af21805f12847f1254"),
    ("trim", "151454e9493d76436007a27b6b3381909d18c7ff374e65e3c12c70a6a5d34268"),
    ("bccomp", "357cfb2a99c45f9c18fbd264ff3e8bf057d69423acd581b91d2b2246c23f7887"),
    ("strval", "67d20334db077567d35888c8a4c9a7830a5a94499a830d7dff05b8598a618247"),
    ("implode", "8b3fe311940a8de619e55bc43848e47dd8b047a3083a5263567eda1486312a46"),
    ("hostname", "e5137fcdee3bd9fda5576fd58d5deb217b31780fa545333a40acb828055713e8"),
];

struct Inputs(u64);

impl Inputs {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = (self.0 * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;

        (self.0 >> 16) as usize % bound
    }

    /// Bytes from an alphabet of 16 half the time, so `strtr`'s pairs meet their bytes.
    fn bytes(&mut self, length: usize) -> Vec<u8> {
        std::iter::repeat_with(|| if self.below(2) == 0 { b'a' + self.below(16) as u8 } else { self.below(256) as u8 })
            .take(length)
            .collect()
    }

    fn spaced(&mut self) -> Vec<u8> {
        let run = |inputs: &mut Self| {
            let length = if inputs.below(4) == 0 { inputs.below(120) } else { inputs.below(4) };
            std::iter::repeat_with(|| b" \n\r\t\x0B\0"[inputs.below(6)]).take(length).collect::<Vec<u8>>()
        };
        let start = run(self);
        let length = self.below(8);
        let middle = self.bytes(length);

        [start, middle, run(self)].concat()
    }

    /// A host name of up to 5 labels, a few of them too long, and a few of its bytes not a name's. All are ASCII, since
    /// the C library of each system reads a higher byte its own way.
    fn name(&mut self) -> Vec<u8> {
        let mut name = Vec::new();
        for label in 0..self.below(6) {
            if label > 0 {
                name.push(b'.');
            }
            let length = if self.below(16) == 0 { 60 + self.below(8) } else { self.below(6) };
            for _ in 0..length {
                name.push(if self.below(24) == 0 { self.below(128) as u8 } else { b"ab0-"[self.below(4)] });
            }
        }
        if self.below(8) == 0 {
            name.push(b'.');
        }

        name
    }

    fn number(&mut self) -> Vec<u8> {
        let mut number = [&b""[..], b"-", b"+"][self.below(3)].to_vec();
        for part in 0..2 {
            if part == 1 {
                if self.below(2) == 0 {
                    break;
                }
                number.push(b'.');
            }
            for _ in 0..self.below(6) {
                number.push(b"0012"[self.below(4)]);
            }
        }
        if self.below(16) == 0 {
            number.extend_from_slice(b"\0x");
        }

        number
    }
}

#[test]
fn byte_loops_answer_random_inputs_as_php_does() {
    let mut inputs = Inputs(1);
    let mut answers: [Sha256; 7] = std::array::from_fn(|_| Sha256::new());
    for _ in 0..70_000 {
        let length = inputs.below(200);
        let text = inputs.bytes(length);
        let pairs = inputs.below(11);
        let from = inputs.bytes(pairs);
        let pairs = inputs.below(11);
        let to = inputs.bytes(pairs);
        let changed = string::strtr(&text, &from, &to);
        answers[0].update(format!("s{}:", changed.len()));
        answers[0].update(&changed);
        answers[1].update(format!("i{};", string::crc32(&text)));
        let spaced = inputs.spaced();
        let trimmed = string::trim(&spaced, None, &mut |_| {});
        answers[2].update(format!("s{}:", trimmed.len()));
        answers[2].update(trimmed);
        let first = inputs.number();
        let second = inputs.number();
        let scale = inputs.below(5) as i64;
        let Ok(compared) = bcmath::bccomp(&first, &second, scale) else {
            panic!("bccomp of two numbers");
        };
        answers[3].update(format!("i{compared};"));
        let magnitude = (inputs.below(0x0001_0000) as i64) << inputs.below(48);
        let value = if inputs.below(2) == 0 { magnitude } else { -magnitude };
        answers[4].update(number::strval(Scalar::Int(value), &mut |_| {}));
        answers[4].update(b";");
        let count = inputs.below(9);
        let pieces: Vec<Vec<u8>> = std::iter::repeat_with(|| {
            let length = inputs.below(12);
            inputs.bytes(length)
        })
        .take(count)
        .collect();
        let pieces: Vec<&[u8]> = pieces.iter().map(Vec::as_slice).collect();
        let length = inputs.below(4);
        let joined = string::implode(&inputs.bytes(length), pieces.iter().copied());
        answers[5].update(format!("s{}:", joined.len()));
        answers[5].update(joined);
        answers[6].update(format!("i{};", u8::from(filter::hostname(&inputs.name()))));
    }
    let digests = answers.map(|answer| crate::hex(answer.finalize()));

    assert_eq!(digests, PHP.map(|(_, digest)| digest.to_owned()));
}

/// `implode` copies a short piece itself, so each length it tells apart joins as Rust's own `join` does.
#[test]
fn implode_joins_pieces_and_separators_of_each_length() {
    let bytes: Vec<u8> = (0..=40).collect();
    for separator in 0..=40 {
        let pieces: Vec<&[u8]> = (0..=40).map(|length| &bytes[40 - length..]).collect();
        let separator = &bytes[..separator];

        assert_eq!(string::implode(separator, pieces.iter().copied()), pieces.join(separator));
    }
}
