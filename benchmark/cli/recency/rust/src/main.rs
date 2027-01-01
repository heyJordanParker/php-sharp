use std::collections::HashMap;

struct Entry {
    key: i64,
    value: i64,
    newer: usize,
    older: usize,
}

struct Recency {
    room: usize,
    places: HashMap<i64, usize>,
    entries: Vec<Entry>,
}

impl Recency {
    fn new(room: usize) -> Self {
        Recency { room, places: HashMap::new(), entries: vec![Entry { key: -1, value: 0, newer: 0, older: 0 }] }
    }

    fn take(&mut self, at: usize) {
        let (newer, older) = (self.entries[at].newer, self.entries[at].older);
        self.entries[newer].older = older;
        self.entries[older].newer = newer;
    }

    fn put(&mut self, at: usize) {
        let first = self.entries[0].older;
        self.entries[at].newer = 0;
        self.entries[at].older = first;
        self.entries[first].newer = at;
        self.entries[0].older = at;
    }

    fn read(&mut self, key: i64) -> Option<i64> {
        let at = *self.places.get(&key)?;
        self.take(at);
        self.put(at);
        Some(self.entries[at].value)
    }

    fn write(&mut self, key: i64, value: i64) {
        let at = if self.places.len() == self.room {
            let last = self.entries[0].newer;
            self.take(last);
            self.places.remove(&self.entries[last].key);
            self.entries[last].key = key;
            self.entries[last].value = value;
            last
        } else {
            self.entries.push(Entry { key, value, newer: 0, older: 0 });
            self.entries.len() - 1
        };
        self.places.insert(key, at);
        self.put(at);
    }
}

fn main() {
    let mut held = Recency::new(64);
    let mut x = 19i64;
    let mut found = 0;
    for _ in 0..150000 {
        x = x * 48271 % 2147483647;
        let key = if x % 7 < 5 { x / 7 % 50 } else { x / 7 % 500 };
        match held.read(key) {
            None => held.write(key, x % 1000),
            Some(value) => found = (found + value) % 1000003,
        }
    }
    println!("{found} {} {}", held.places.len(), held.entries[held.entries[0].older].key);
}
