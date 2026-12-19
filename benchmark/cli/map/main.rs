use std::collections::HashMap;

fn main() {
    let mut counts: HashMap<i64, i64> = HashMap::new();
    for i in 0..1_000_000i64 {
        *counts.entry((i * 31) % 10_007).or_insert(0) += 1;
    }
    let mut checked: i64 = 0;
    for j in 0..20_000i64 {
        checked += counts.get(&j).copied().unwrap_or(0);
    }
    println!("{} {}", counts.len(), checked);
}
