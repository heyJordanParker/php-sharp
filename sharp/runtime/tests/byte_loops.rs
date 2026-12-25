//! `strtr`, `crc32`, `trim`, `bccomp` and `strval` answer 70,000 random inputs, long enough for their vector paths where they have one, as PHP 8.5 does.
//! `byte_loops.php` makes the same inputs and prints each digest.

use sha2::Digest;
use sha2::Sha256;
use sharp_runtime::bcmath;
use sharp_runtime::number;
use sharp_runtime::string;
use sharp_runtime::Scalar;

const PHP: [(&str, &str); 5] = [
    ("strtr", "cda03d041688baac8465d48c2799da498a7d5e6e681c1d942e528c8eeffd8273"),
    ("crc32", "c2fe122f1920c54946cc993025b3ce910533d4bb28942e518ce81de18846f1ff"),
    ("trim", ""),
    ("bccomp", ""),
    ("strval", ""),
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
    let mut answers: [Sha256; 5] = std::array::from_fn(|_| Sha256::new());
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
    }
    let digests = answers.map(|answer| answer.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>());

    assert_eq!(digests, PHP.map(|(_, digest)| digest.to_owned()));
}
