use std::collections::HashMap;

#[derive(Default)]
struct Counter {
    known: HashMap<String, i64>,
}

impl Counter {
    fn ways(&mut self, row: i64, column: i64) -> i64 {
        if row == 0 || column == 0 {
            return 1;
        }
        let key = format!("{row},{column}");
        if let Some(known) = self.known.get(&key) {
            return *known;
        }
        let found = (self.ways(row - 1, column) + self.ways(row, column - 1)) % 1000003;
        self.known.insert(key, found);
        found
    }
}

fn main() {
    let mut counter = Counter::default();
    let mut sum = 0;
    for turn in 0..8 {
        sum = (sum * 31 + Counter::default().ways(40 + turn, 30)) % 1000003;
    }
    println!("{sum} {}", counter.ways(12, 12));
}
