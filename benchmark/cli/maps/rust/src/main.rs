use std::collections::HashMap;

fn main() {
    let mut counts: HashMap<i64, i64> = HashMap::new();
    let mut x = 1i64;
    for _ in 0..5_000_000 {
        x = x * 16807 % 2147483647;
        *counts.entry(x % 500_000).or_insert(0) += 1;
    }
    let most = counts.values().max().unwrap();
    let sum: i64 = counts.iter().map(|(key, count)| key * count).sum();
    let found = (0..5_000_000i64).filter(|i| counts.contains_key(i)).count();
    println!("{} {most} {sum} {found}", counts.len());
}
