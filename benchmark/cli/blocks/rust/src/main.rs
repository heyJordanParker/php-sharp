use sha2::Digest;
use sha2::Sha256;

struct Block {
    number: i64,
    nonce: i64,
    hash: String,
}

impl Block {
    fn new(number: i64, before: &str, moves: &[String], nonce: i64) -> Self {
        let digest = Sha256::digest(format!("{number} {before} {} {nonce}", moves.join(";")));
        let hash = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Self { number, nonce, hash }
    }

    fn is_mined(&self, zeros: usize) -> bool {
        self.hash.starts_with(&"0".repeat(zeros))
    }
}

fn mined(number: i64, before: &str) -> Block {
    let moves: Vec<String> =
        (0..5).map(|index| format!("{} pays {index} to {}", number * 31 % 90, number * index % 70)).collect();
    (0..).map(|nonce| Block::new(number, before, &moves, nonce)).find(|block| block.is_mined(2)).unwrap()
}

fn main() {
    let mut chain: Vec<Block> = Vec::new();
    let mut before = "0".repeat(64);
    for number in 0..200 {
        let block = mined(number, &before);
        before = block.hash.clone();
        chain.push(block);
    }
    for block in chain.iter().take(3) {
        println!("{} {} {}", block.number, block.nonce, block.hash);
    }
    println!("{} tries", chain.iter().map(|block| block.nonce).sum::<i64>());
}
