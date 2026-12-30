fn main() {
    let mut data: Vec<u8> = Vec::new();
    let mut x = 3i64;
    for _ in 0..200000 {
        x = x * 48271 % 2147483647;
        data.push((x % 256) as u8);
    }
    let mut sum = 0i64;
    for block in data.chunks_exact(64) {
        let mut hash = 5381i64;
        for &byte in block {
            hash = (hash * 33 ^ i64::from(byte)) & 4294967295;
        }
        sum = (sum + hash) % 1_000_000_007;
    }
    let mut checksum = 0i64;
    for &byte in &data {
        checksum ^= i64::from(byte);
        for _ in 0..8 {
            checksum = if checksum & 1 == 1 { (checksum >> 1) ^ 3988292384 } else { checksum >> 1 };
        }
    }
    println!("{sum} {checksum}");
}
