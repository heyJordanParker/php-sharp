use serde::Deserialize;
use serde::Serialize;

#[derive(Serialize, Deserialize)]
struct Order {
    id: i64,
    customer: String,
    total: f64,
    paid: bool,
    items: Vec<i64>,
}

fn main() {
    let orders: Vec<Order> = (0..200_000)
        .map(|id| Order {
            id,
            customer: format!("customer {}", id % 5000),
            total: id as f64 / 4.0,
            paid: id % 3 == 0,
            items: vec![id, id + 1, id + 2],
        })
        .collect();
    let mut text = serde_json::to_string(&orders).expect("the orders are written");
    let mut size = 0;
    let mut paid = 0.0;
    for _ in 0..5 {
        let read: Vec<Order> = serde_json::from_str(&text).expect("the orders are read");
        for order in &read {
            if order.paid {
                paid += order.total;
            }
        }
        text = serde_json::to_string(&read).expect("the orders are written");
        size += text.len();
    }
    println!("{size} {}", paid as i64);
}
