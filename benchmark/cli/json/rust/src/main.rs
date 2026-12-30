use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Line {
    sku: String,
    quantity: i64,
}

#[derive(Serialize, Deserialize)]
struct Order {
    id: i64,
    customer: String,
    total: f64,
    paid: bool,
    lines: Vec<Line>,
}

fn main() {
    let orders: Vec<Order> = (0..100_000i64)
        .map(|i| Order {
            id: i,
            customer: format!("customer {}", i % 1000),
            total: i as f64 * 0.25,
            paid: i % 3 == 0,
            lines: vec![
                Line { sku: format!("sku-{}", i % 77), quantity: i % 5 + 1 },
                Line { sku: "gift".to_owned(), quantity: 1 },
            ],
        })
        .collect();
    let text = serde_json::to_string(&orders).unwrap();
    let read: Vec<Order> = serde_json::from_str(&text).unwrap();
    let (mut quantity, mut total) = (0, 0.0);
    for order in &read {
        total += order.total;
        for line in &order.lines {
            quantity += line.quantity;
        }
    }
    println!("{} {} {quantity} {}", text.chars().count(), read.len(), total as i64);
}
