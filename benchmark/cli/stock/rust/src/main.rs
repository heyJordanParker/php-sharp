use std::collections::HashMap;

struct Item {
    id: i64,
    kind: String,
    price: f64,
    amount: i64,
}

fn main() {
    let mut items = Vec::new();
    for i in 0..100000i64 {
        items.push(Item { id: i, kind: format!("kind-{}", i % 50), price: (i * 37 % 1000) as f64 / 10.0, amount: i * 13 % 100 });
    }
    for round in 0..5 {
        let mut dear: Vec<&Item> = items.iter().filter(|item| item.price > 20.0 + f64::from(round)).collect();
        dear.sort_by(|a, b| a.price.total_cmp(&b.price));
        let mut order: Vec<&str> = Vec::new();
        let mut kinds: HashMap<&str, Vec<&Item>> = HashMap::new();
        for item in dear {
            kinds
                .entry(&item.kind)
                .or_insert_with(|| {
                    order.push(&item.kind);
                    Vec::new()
                })
                .push(item);
        }
        for kind in order {
            if kind.ends_with('7') {
                let found = &kinds[kind];
                let sum: f64 = found.iter().map(|item| item.price * item.amount as f64).sum();
                println!("{kind} {} {} {}", found.len(), sum.round(), found[0].id);
            }
        }
    }
}
