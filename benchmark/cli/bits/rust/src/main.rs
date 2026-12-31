fn table() -> Vec<i64> {
    let mut table = Vec::new();
    for index in 0..256 {
        let mut value: i64 = index;
        for _ in 0..8 {
            value = if value & 1 == 1 { (value >> 1) ^ 0xEDB88320 } else { value >> 1 };
        }
        table.push(value);
    }
    table
}

fn main() {
    let table = table();
    let mut bytes: Vec<i64> = Vec::new();
    let mut seed: i64 = 5;
    for _ in 0..1000000 {
        seed = seed * 16807 % 2147483647;
        bytes.push(seed & 255);
    }
    let mut sum = 0;
    for turn in 0..50 {
        let mut hash: i64 = 0xFFFFFFFF ^ turn;
        for &byte in &bytes {
            hash = table[((hash ^ byte) & 255) as usize] ^ (hash >> 8);
        }
        sum ^= hash;
    }
    println!("{sum}");
}
