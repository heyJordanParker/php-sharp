use std::collections::BTreeMap;

fn main() {
    let mut scores = BTreeMap::new();
    let mut x = 1i64;
    for i in 0..20_000i64 {
        x = x * 48271 % 2147483647;
        scores.insert(x % 50000, i);
    }
    let mut sum = 0i64;
    for _ in 0..200_000 {
        x = x * 48271 % 2147483647;
        sum += scores.range(..=x % 50000).next_back().map_or(0, |(key, _)| *key);
        sum += scores.get(&(x % 50000)).copied().unwrap_or(1);
    }
    for (key, value) in &scores {
        sum = (sum * 31 + key + value) % 1_000_003;
    }
    println!("{} {sum}", scores.len());
}
