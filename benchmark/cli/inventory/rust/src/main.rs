use std::collections::HashMap;

struct Item {
    code: String,
    count: i64,
}

#[derive(Default)]
struct Depot {
    places: HashMap<String, usize>,
    items: Vec<Item>,
}

impl Depot {
    fn stores(&mut self, code: &str, count: i64) {
        if let Some(at) = self.places.get(code) {
            self.items[*at].count += count;
        } else {
            self.places.insert(code.to_string(), self.items.len());
            self.items.push(Item { code: code.to_string(), count });
        }
    }

    fn takes(&mut self, code: &str, count: i64) -> Result<(), String> {
        let at = *self.places.get(code).ok_or_else(|| format!("no {code}"))?;
        let item = &mut self.items[at];
        if item.count < count {
            return Err(format!("too few of {code}"));
        }
        item.count -= count;
        Ok(())
    }

    fn total(&self) -> i64 {
        self.items.iter().map(|item| item.count).sum()
    }

    fn fullest(&self) -> &str {
        let mut best = &self.items[0];
        for item in &self.items {
            if item.count > best.count {
                best = item;
            }
        }
        &best.code
    }
}

fn main() {
    let mut depot = Depot::default();
    let mut x = 83i64;
    let mut refused = 0;
    for _ in 0..40000 {
        x = x * 48271 % 2147483647;
        let code = format!("sku{}", x % 60);
        let count = x / 60 % 20 + 1;
        if x % 3 == 0 {
            if depot.takes(&code, count).is_err() {
                refused += 1;
            }
        } else {
            depot.stores(&code, count);
        }
    }
    println!("{refused} {} {}", depot.total(), depot.fullest());
}
