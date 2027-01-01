use std::collections::HashMap;

fn main() {
    let mut counts: HashMap<i64, i64> = HashMap::new();
    let mut seed: i64 = 7;
    for _ in 0..5_000_000 {
        seed = seed * 16807 % 2147483647;
        *counts.entry(seed % 500_000).or_insert(0) += 1;
    }
    println!("{} {}", counts.len(), counts.values().max().expect("a count"));
}
