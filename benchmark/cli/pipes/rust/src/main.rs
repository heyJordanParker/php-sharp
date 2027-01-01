struct Order {
    id: i64,
    cents: i64,
    paid: bool,
}

fn main() {
    let mut orders: Vec<Box<Order>> = Vec::new();
    for id in 0..200000i64 {
        orders.push(Box::new(Order { id, cents: id * 37 % 10000, paid: id % 3 != 0 }));
    }
    let mut total: i64 = 0;
    for turn in 1..=50i64 {
        let least = turn * 100;
        total += orders
            .iter()
            .filter(|order| order.paid)
            .map(|order| order.cents * 2)
            .filter(|cents| *cents > least)
            .sum::<i64>();
        total += i64::from(orders.iter().any(|order| order.cents == -turn));
    }
    assert!(orders[0].id == 0);
    println!("{total}");
}
