use std::collections::BTreeMap;
use std::collections::HashMap;

fn main() {
    let room = 1000;
    // Each key with its value and when it was used last, and each of those times with its key.
    let mut held: HashMap<i64, (i64, i64)> = HashMap::new();
    let mut used: BTreeMap<i64, i64> = BTreeMap::new();
    let (mut hits, mut sum, mut x) = (0, 0, 3i64);
    for i in 0..400000i64 {
        x = x * 48271 % 2147483647;
        let key = if x % 7 < 5 { x % 900 } else { x % 5000 };
        if let Some((value, at)) = held.get_mut(&key) {
            hits += 1;
            sum += *value;
            *value += 1;
            used.remove(at);
            *at = i;
        } else {
            if held.len() == room
                && let Some((_, oldest)) = used.pop_first()
            {
                held.remove(&oldest);
            }
            held.insert(key, (i % 100, i));
        }
        used.insert(i, key);
    }
    println!("{hits} {sum} {}", held.len());
}
