use std::collections::HashMap;
use std::fmt;

#[derive(Debug)]
struct Shortage {
    item: String,
    missing: i64,
}

impl fmt::Display for Shortage {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} of {} are missing", self.missing, self.item)
    }
}

impl std::error::Error for Shortage {}

trait Movement {
    fn apply(&self, warehouse: &mut Warehouse) -> Result<(), Shortage>;
    fn worth(&self, price: i64) -> i64;
}

struct Delivery {
    item: String,
    amount: i64,
    shelf: String,
}

impl Movement for Delivery {
    fn apply(&self, warehouse: &mut Warehouse) -> Result<(), Shortage> {
        warehouse.put(&self.shelf, &self.item, self.amount);
        Ok(())
    }

    fn worth(&self, price: i64) -> i64 {
        self.amount * price
    }
}

struct Sale {
    item: String,
    amount: i64,
}

impl Movement for Sale {
    fn apply(&self, warehouse: &mut Warehouse) -> Result<(), Shortage> {
        warehouse.take(&self.item, self.amount)
    }

    fn worth(&self, price: i64) -> i64 {
        -(self.amount * price)
    }
}

struct Transfer {
    item: String,
    amount: i64,
    from: String,
    to: String,
}

impl Movement for Transfer {
    fn apply(&self, warehouse: &mut Warehouse) -> Result<(), Shortage> {
        let moved = warehouse.take_from(&self.from, &self.item, self.amount);
        warehouse.put(&self.to, &self.item, moved);
        Ok(())
    }

    fn worth(&self, _: i64) -> i64 {
        0
    }
}

#[derive(Default)]
struct Warehouse {
    order: Vec<String>,
    shelves: HashMap<String, HashMap<String, i64>>,
}

impl Warehouse {
    fn put(&mut self, shelf: &str, item: &str, amount: i64) {
        if !self.shelves.contains_key(shelf) {
            self.order.push(shelf.to_owned());
        }
        *self.shelves.entry(shelf.to_owned()).or_default().entry(item.to_owned()).or_default() += amount;
    }

    fn take_from(&mut self, shelf: &str, item: &str, amount: i64) -> i64 {
        let Some(items) = self.shelves.get_mut(shelf) else {
            return 0;
        };
        let held = items.get(item).copied().unwrap_or_default();
        let taken = held.min(amount);
        if taken == held {
            items.remove(item);
        } else {
            items.insert(item.to_owned(), held - taken);
        }
        taken
    }

    fn take(&mut self, item: &str, amount: i64) -> Result<(), Shortage> {
        let held: i64 = self.shelves.values().map(|items| items.get(item).copied().unwrap_or_default()).sum();
        if held < amount {
            return Err(Shortage { item: item.to_owned(), missing: amount - held });
        }
        let mut left = amount;
        for shelf in self.order.clone() {
            if left == 0 {
                break;
            }
            left -= self.take_from(&shelf, item, left);
        }
        Ok(())
    }

    fn report(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .shelves
            .iter()
            .map(|(shelf, items)| {
                format!("{shelf:<6} {} items, {:>7} pieces", items.len(), items.values().sum::<i64>())
            })
            .collect();
        lines.sort();
        lines
    }
}

fn movement(seed: usize) -> Box<dyn Movement> {
    let items = ["lamp", "chair", "desk", "shelf", "rug", "mirror", "clock"];
    let shelves = ["north", "south", "east", "west", "cellar"];
    let item = items[seed % 7].to_owned();
    let amount = (seed / 8 % 20 + 1) as i64;
    match seed / 1024 % 7 {
        0 | 1 => Box::new(Delivery { item, amount: amount + 6, shelf: shelves[seed / 64 % 5].to_owned() }),
        2 | 3 => Box::new(Transfer {
            item,
            amount,
            from: shelves[seed / 64 % 5].to_owned(),
            to: shelves[seed / 512 % 5].to_owned(),
        }),
        _ => Box::new(Sale { item, amount }),
    }
}

fn main() {
    let mut warehouse = Warehouse::default();
    let mut order = Vec::new();
    let mut shortages: HashMap<String, i64> = HashMap::new();
    let (mut seed, mut worth) = (21usize, 0);
    for _ in 0..100000 {
        seed = seed * 16807 % 2147483647;
        let movement = movement(seed);
        match movement.apply(&mut warehouse) {
            Ok(()) => worth += movement.worth(3),
            Err(shortage) => {
                if !shortages.contains_key(&shortage.item) {
                    order.push(shortage.item.clone());
                }
                *shortages.entry(shortage.item).or_default() += shortage.missing;
            }
        }
    }
    for line in warehouse.report() {
        println!("{line}");
    }
    println!("worth {worth}");
    for item in order {
        println!("{item} {}", shortages[&item]);
    }
}
