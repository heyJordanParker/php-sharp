use std::collections::HashMap;
use std::fmt;

#[derive(Debug)]
struct Shortage(String);

impl fmt::Display for Shortage {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(&self.0)
    }
}

impl std::error::Error for Shortage {}

struct Item {
    count: i64,
    price: i64,
}

struct Store {
    items: HashMap<String, Item>,
}

impl Store {
    fn add(&mut self, name: &str, count: i64, price: i64) {
        match self.items.get_mut(name) {
            Some(item) => {
                item.count += count;
                item.price = price;
            }
            None => {
                self.items.insert(name.to_string(), Item { count, price });
            }
        }
    }

    fn take(&mut self, name: &str, count: i64) -> Result<(), Box<dyn std::error::Error>> {
        let held = self.items.get(name).map_or(0, |item| item.count);
        if held < count {
            return Err(Box::new(Shortage(format!("{count} of {name} were asked for, and {held} are there"))));
        }
        if let Some(item) = self.items.get_mut(name) {
            item.count -= count;
        }
        Ok(())
    }
}

fn main() {
    let mut store = Store { items: HashMap::new() };
    let names = ["bolt", "nut", "washer", "screw", "nail", "hinge", "bracket", "plate"];
    let mut x = 61i64;
    let (mut refused, mut messages) = (0, 0);
    for _ in 0..100000 {
        x = x * 48271 % 2147483647;
        let name = names[(x % 8) as usize];
        let count = x / 8 % 20 + 1;
        if x % 5 < 2 {
            store.add(name, count, x % 100);
        } else if let Err(error) = store.take(name, count) {
            refused += 1;
            messages += error.to_string().len();
        }
    }
    println!("{refused} {messages} {}", store.items.values().map(|item| item.count * item.price).sum::<i64>());
}
