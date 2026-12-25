//! `strtr` and `crc32` answer 70,000 random inputs, long enough for their vector paths, as PHP 8.5 does.
//! `byte_loops.php` makes the same inputs and prints each digest.

use sha2::Digest;
use sha2::Sha256;
use sharp_runtime::string;

const PHP: [(&str, &str); 2] = [
    ("strtr", "cda03d041688baac8465d48c2799da498a7d5e6e681c1d942e528c8eeffd8273"),
    ("crc32", "c2fe122f1920c54946cc993025b3ce910533d4bb28942e518ce81de18846f1ff"),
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
}

#[test]
fn strtr_and_crc32_answer_random_inputs_as_php_does() {
    let mut inputs = Inputs(1);
    let mut answers = [Sha256::new(), Sha256::new()];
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
    }
    let digests = answers.map(|answer| answer.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>());

    assert_eq!(digests, PHP.map(|(_, digest)| digest.to_owned()));
}
