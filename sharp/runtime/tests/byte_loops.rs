//! `strtr`, `crc32`, `trim`, `bccomp`, `strval`, `implode` and
//! `filter_var`'s hostname check answer 70,000 random inputs, long enough for their vector paths where they have one, as PHP 8.5 does.
//! `byte_loops.php` makes the same inputs and prints each digest.

use sha2::Digest;
use sha2::Sha256;
use sharp_runtime::bcmath;
use sharp_runtime::filter;
use sharp_runtime::number;
use sharp_runtime::string;
use sharp_runtime::Scalar;

const PHP: [(&str, &str); 7] = [
    ("strtr", "fb8c3421ebf4a4fc12e3a99d282947c6472cc3dfe273ba5a2c6b95f66d6bb641"),
    ("crc32", "7932054e9a3d85ad65f69642a3a796874e4830576fc15fd66da277b7b61ca823"),
    ("trim", "f71b5031344d381080490115ba1bfba4dd6e4c9e615f8ae955eda27305404ce6"),
    ("bccomp", "cd527b80b8fff396b61d6adb116e1ca4da978c764dfd911c948eab99ffe87d8a"),
    ("strval", "f64be48553076f362b518687477c0338748743fa44793971c7fd713df03bd696"),
    ("implode", ""),
    ("hostname", ""),
];

struct Inputs(u64);

impl Inputs {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = (self.0 * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;

        (self.0 >> 16) as usize % bound
    }

    /// Bytes from an alphabet of 16 half the time, so `strtr`'s pairs meet their bytes.
    fn bytes(&mut self, length: usize) -> Vec<u8> {
        (0..length).map(|_| if self.below(2) == 0 { b'a' + self.below(16) as u8 } else { self.below(256) as u8 }).collect()
    }

    fn spaced(&mut self) -> Vec<u8> {
        let mut run = |inputs: &mut Self| {
            let length = if inputs.below(4) == 0 { inputs.below(120) } else { inputs.below(4) };
            (0..length).map(|_| b" \n\r\t\x0B\0"[inputs.below(6)]).collect::<Vec<u8>>()
        };
        let start = run(self);
        let length = self.below(8);
        let middle = self.bytes(length);

        [start, middle, run(self)].concat()
    }

    /// A host name of up to 5 labels, a few of them too long, and a few of its bytes not a name's.
    fn name(&mut self) -> Vec<u8> {
        let mut name = Vec::new();
        for label in 0..self.below(6) {
            if label > 0 {
                name.push(b'.');
            }
            let length = if self.below(16) == 0 { 60 + self.below(8) } else { self.below(6) };
            for _ in 0..length {
                name.push(if self.below(24) == 0 { self.below(256) as u8 } else { b"ab0-"[self.below(4)] });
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
        answers[3].update(format!("i{};", bcmath::bccomp(&first, &second, scale).unwrap()));
        let magnitude = (inputs.below(65_536) as i64) << inputs.below(48);
        let value = if inputs.below(2) == 0 { magnitude } else { -magnitude };
        answers[4].update(number::strval(Scalar::Int(value), &mut |_| {}));
        answers[4].update(b";");
        let count = inputs.below(9);
        let pieces: Vec<Vec<u8>> = (0..count).map(|_| {
            let length = inputs.below(12);
            inputs.bytes(length)
        }).collect();
        let pieces: Vec<&[u8]> = pieces.iter().map(Vec::as_slice).collect();
        let length = inputs.below(4);
        let joined = string::implode(&inputs.bytes(length), &pieces);
        answers[5].update(format!("s{}:", joined.len()));
        answers[5].update(joined);
        answers[6].update(format!("i{};", u8::from(filter::hostname(&inputs.name()))));
    }
    let digests = answers.map(|answer| answer.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>());

    assert_eq!(digests, PHP.map(|(_, digest)| digest.to_owned()));
}
