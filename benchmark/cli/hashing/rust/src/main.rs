fn hashed(text: &str) -> i64 {
    let mut hash = 2166136261i64;
    for point in text.chars() {
        hash = (hash ^ point as i64) * 16777619 & 0xFFFFFFFF;
    }
    hash
}

fn mixed(value: i64) -> i64 {
    let mut held = value & 0xFFFFFFFF;
    held ^= held >> 16;
    held = held * 0x45D9F3B & 0xFFFFFFFF;
    held ^= held >> 13;
    held = held * 0x119DE1F3 & 0xFFFFFFFF;
    held ^ held >> 16
}

fn main() {
    let mut buckets = vec![0i64; 64];
    let mut sum = 0;
    for i in 0..60000 {
        let hash = hashed(&format!("user-{i}@example.com"));
        buckets[(mixed(hash) % 64) as usize] += 1;
        sum = (sum + hash) % 1000000007;
    }
    println!("{sum} {}", buckets.iter().max().unwrap());
}
