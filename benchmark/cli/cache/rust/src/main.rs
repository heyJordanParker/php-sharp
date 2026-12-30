use std::collections::HashMap;

fn main() {
    let mut cache: HashMap<i64, String> = HashMap::new();
    let mut order: Vec<i64> = Vec::new();
    let mut first = 0;
    let mut hits = 0;
    let mut seed: i64 = 11;
    for _ in 0..2000000 {
        seed = seed * 16807 % 2147483647;
        let key = seed % 20000 * (seed % 3);
        if let Some(found) = cache.get(&key) {
            hits += found.chars().count();
            continue;
        }
        cache.insert(key, format!("value {key}"));
        order.push(key);
        if cache.len() > 10000 {
            cache.remove(&order[first]);
            first += 1;
        }
    }
    println!("{} {} {}", hits, cache.len(), first);
}
