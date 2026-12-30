use std::collections::{BTreeMap, HashMap};

/// The entries by their keys, each with the turn it was last used in, and the keys by those turns.
struct Cache {
    size: usize,
    turn: u64,
    held: HashMap<i64, (String, u64)>,
    used: BTreeMap<u64, i64>,
}

impl Cache {
    fn get(&mut self, key: i64) -> Option<&str> {
        let (value, used) = self.held.get_mut(&key)?;
        self.used.remove(used);
        self.turn += 1;
        *used = self.turn;
        self.used.insert(self.turn, key);

        Some(value)
    }

    fn set(&mut self, key: i64, value: String) {
        if let Some((_, used)) = self.held.remove(&key) {
            self.used.remove(&used);
        }
        if self.held.len() == self.size
            && let Some((_, oldest)) = self.used.pop_first()
        {
            self.held.remove(&oldest);
        }
        self.turn += 1;
        self.held.insert(key, (value, self.turn));
        self.used.insert(self.turn, key);
    }
}

fn main() {
    let mut cache = Cache { size: 1000, turn: 0, held: HashMap::new(), used: BTreeMap::new() };
    let (mut x, mut hits, mut length) = (1i64, 0, 0);
    for _ in 0..500_000 {
        x = x * 48271 % 2147483647;
        let key = x % 1500;
        if let Some(found) = cache.get(key) {
            hits += 1;
            length += found.chars().count();
        } else {
            cache.set(key, format!("value {key}"));
        }
    }
    println!("{hits} {length}");
}
