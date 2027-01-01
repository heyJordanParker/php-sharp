use std::collections::HashMap;
use std::fmt::Write;

use chrono::Datelike;
use chrono::NaiveDate;
use rust_decimal::Decimal;

struct Order {
    day: NaiveDate,
    customer: String,
    quantity: i64,
    price: Decimal,
}

impl Order {
    fn total(&self) -> Decimal {
        self.price * Decimal::from(self.quantity)
    }

    fn parse(line: &str) -> Result<Order, String> {
        let fields: Vec<&str> = line.split(',').collect();
        let [id, day, customer, _product, quantity, price] = fields[..] else {
            return Err(format!("{line} has no six fields"));
        };
        let refused = || format!("{line} is no order");
        id.parse::<i64>().map_err(|_| refused())?;

        Ok(Order {
            day: NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| refused())?,
            customer: customer.trim().to_owned(),
            quantity: quantity.parse().map_err(|_| refused())?,
            price: price.parse().map_err(|_| refused())?,
        })
    }
}

#[derive(Default)]
struct Totals {
    orders: i64,
    pieces: i64,
    revenue: Decimal,
}

impl Totals {
    fn add(&mut self, order: &Order) {
        self.orders += 1;
        self.pieces += order.quantity;
        self.revenue += order.total();
    }
}

fn orders(count: i64) -> String {
    let products = ["lamp", "chair", "table", "sofa", "shelf", "carpet", "mirror"];
    let mut text = String::new();
    let mut seed = 7i64;
    for id in 1..=count {
        seed = seed * 16807 % 2147483647;
        writeln!(
            text,
            "{id},2026-{:02}-{:02}, Customer {} ,{},{},{}.{:02}",
            seed % 12 + 1,
            seed % 28 + 1,
            seed % 2000,
            products[(seed % 7) as usize],
            seed % 9 + 1,
            seed % 500,
            seed % 100
        )
        .unwrap();
    }
    text.push_str("broken line\n");
    text
}

fn main() {
    let mut customers: HashMap<String, Totals> = HashMap::new();
    let mut months: HashMap<String, Totals> = HashMap::new();
    let mut refused = 0;
    for line in orders(200000).trim_end().split('\n') {
        match Order::parse(line) {
            Ok(order) => {
                customers.entry(order.customer.clone()).or_default().add(&order);
                months.entry(format!("{}-{:02}", order.day.year(), order.day.month())).or_default().add(&order);
            }
            Err(_) => refused += 1,
        }
    }
    println!("{} customers, {refused} refused", customers.len());
    let mut best: Vec<_> = customers.iter().collect();
    best.sort_by(|one, other| other.1.revenue.cmp(&one.1.revenue));
    for (customer, totals) in best.iter().take(10) {
        println!("{customer:<16} {:>6} {:>12}", totals.orders, totals.revenue.to_string());
    }
    let mut months: Vec<_> = months.iter().collect();
    months.sort_by(|one, other| one.0.cmp(other.0));
    for (month, totals) in months {
        println!("{month} {} {}", totals.pieces, totals.revenue);
    }
}
