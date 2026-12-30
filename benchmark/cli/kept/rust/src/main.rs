use std::collections::HashMap;

struct Shelf {
    values: HashMap<i64, i64>,
    order: Vec<i64>,
    missed: i64,
    room: usize,
}

impl Shelf {
    fn read(&mut self, key: i64) -> i64 {
        if let Some(&found) = self.values.get(&key) {
            let at = self.order.iter().position(|&held| held == key).unwrap();
            self.order.remove(at);
            self.order.push(key);
            return found;
        }
        self.missed += 1;
        if self.order.len() == self.room {
            let first = self.order.remove(0);
            self.values.remove(&first);
        }
        self.values.insert(key, key * key % 1009);
        self.order.push(key);
        self.values[&key]
    }
}

fn main() {
    let mut shelf = Shelf { values: HashMap::new(), order: Vec::new(), missed: 0, room: 50 };
    let mut sum = 0;
    let mut x = 5i64;
    for _ in 0..150000 {
        x = x * 48271 % 2147483647;
        sum += shelf.read(if x % 5 == 0 { x % 1000 } else { x % 40 });
    }
    println!("{sum} {}", shelf.missed);
}
