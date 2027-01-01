#[derive(Clone)]
struct Item {
    name: String,
    weight: usize,
    value: i64,
}

struct Packer {
    items: Vec<Item>,
}

impl Packer {
    fn best(&self, room: usize) -> Vec<Item> {
        let mut best = vec![vec![0i64; room + 1]];
        for (index, item) in self.items.iter().enumerate() {
            let before = &best[index];
            let row = (0..=room)
                .map(|weight| {
                    let without = before[weight];
                    if item.weight <= weight { without.max(before[weight - item.weight] + item.value) } else { without }
                })
                .collect();
            best.push(row);
        }
        let mut packed = Vec::new();
        let mut left = room;
        for index in (1..=self.items.len()).rev() {
            if best[index][left] != best[index - 1][left] {
                let item = self.items[index - 1].clone();
                left -= item.weight;
                packed.push(item);
            }
        }
        packed.reverse();
        packed
    }

    fn orders(&self, count: usize, limit: usize) -> i64 {
        placed(&[], &self.items[..count], limit)
    }
}

fn placed(done: &[Item], rest: &[Item], limit: usize) -> i64 {
    if rest.is_empty() {
        return 1;
    }
    let mut orders = 0;
    for (index, item) in rest.iter().enumerate() {
        if done.last().is_none_or(|last| last.weight + item.weight <= limit) {
            let mut next = done.to_vec();
            next.push(item.clone());
            orders += placed(&next, &[&rest[..index], &rest[index + 1..]].concat(), limit);
        }
    }
    orders
}

fn main() {
    let mut items = Vec::new();
    let mut seed = 12usize;
    for index in 0..200 {
        seed = seed * 16807 % 2147483647;
        let value = (seed / 128 % 500 + 1) as i64;
        items.push(Item { name: format!("item {index}"), weight: seed % 90 + 10, value });
    }
    let packer = Packer { items };
    let packed = packer.best(5000);
    let weight: usize = packed.iter().map(|item| item.weight).sum();
    let value: i64 = packed.iter().map(|item| item.value).sum();
    println!("{} items weigh {weight} and are worth {value}", packed.len());
    let names: Vec<&str> = packed.iter().take(5).map(|item| item.name.as_str()).collect();
    println!("{}", names.join(", "));
    println!("{} orders", packer.orders(8, 120));
}
