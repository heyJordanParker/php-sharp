use std::collections::HashMap;

struct Sale {
    id: i64,
    region: String,
    product: String,
    quantity: i64,
    price: f64,
}

impl Sale {
    fn total(&self) -> f64 {
        self.quantity as f64 * self.price
    }
}

/// The items under each key, the keys in the order they first came.
fn group_by<'a, 'k>(items: &'a [Sale], key: impl Fn(&'a Sale) -> &'k str) -> Vec<(&'k str, Vec<&'a Sale>)> {
    let mut places: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<(&str, Vec<&Sale>)> = Vec::new();
    for item in items {
        let key = key(item);
        let place = *places.entry(key).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[place].1.push(item);
    }

    groups
}

fn main() {
    let regions = ["north", "east", "south", "west"];
    let sales: Vec<Sale> = (0..300_000usize)
        .map(|i| Sale {
            id: i as i64,
            region: regions[i * 7 % 4].to_owned(),
            product: format!("product-{}", i * 13 % 500),
            quantity: (i % 9 + 1) as i64,
            price: (i % 1000) as f64 * 0.5,
        })
        .collect();
    let large: Vec<f64> = sales.iter().filter(|sale| sale.quantity > 4).map(Sale::total).collect();
    let sum: f64 = large.iter().sum();
    println!("{} {}", large.len(), sum as i64);
    for (region, held) in group_by(&sales, |sale| &sale.region) {
        let quantity: i64 = held.iter().map(|sale| sale.quantity).sum();
        let mut best = held[0];
        for sale in &held[1..] {
            if sale.total() > best.total() {
                best = sale;
            }
        }
        println!("{region} {} {quantity} {}", held.len(), best.id);
    }
    let mut top: Vec<(&str, f64)> = group_by(&sales, |sale| &sale.product)
        .into_iter()
        .map(|(product, held)| (product, held.iter().map(|sale| sale.total()).sum()))
        .collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (product, total) in &top[..5] {
        println!("{product} {}", *total as i64);
    }
}
