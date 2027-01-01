use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::HashMap;
use std::str::FromStr;

#[allow(dead_code)]
struct Line {
    product: String,
    quantity: i64,
    price: Decimal,
    rate: Decimal,
}

impl Line {
    fn net(&self) -> Decimal {
        (self.price * Decimal::from(self.quantity)).round_dp(2)
    }

    fn tax(&self) -> Decimal {
        (self.net() * self.rate).round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
    }
}

#[allow(dead_code)]
struct Invoice {
    number: i64,
    customer: String,
    lines: Vec<Line>,
}

impl Invoice {
    fn net(&self) -> Decimal {
        let mut net = Decimal::ZERO;
        for line in &self.lines {
            net += line.net();
        }
        net
    }

    fn total(&self) -> Decimal {
        let mut total = self.net();
        for line in &self.lines {
            total += line.tax();
        }
        total
    }
}

fn invoices() -> Vec<Invoice> {
    let rates = [Decimal::from_str("0.20").unwrap(), Decimal::from_str("0.09").unwrap(), Decimal::ZERO];
    let mut invoices = Vec::new();
    let mut seed: i64 = 42;
    for number in 0..20000 {
        let mut invoice = Invoice { number, customer: format!("customer {}", number * 7 % 500), lines: Vec::new() };
        for _ in 0..=number % 5 {
            seed = (seed * 1103515245 + 12345) % 2147483648;
            let price = Decimal::from_str(&format!("{}.{:02}", seed / 1000 % 400, seed % 100)).unwrap();
            invoice.lines.push(Line {
                product: format!("product {}", seed % 90),
                quantity: seed / 7 % 9 + 1,
                price,
                rate: rates[(seed / 11 % 3) as usize],
            });
        }
        invoices.push(invoice);
    }
    invoices
}

fn main() {
    let invoices = invoices();
    let mut revenue = Decimal::ZERO;
    let mut customers: HashMap<&str, Decimal> = HashMap::new();
    for invoice in &invoices {
        let total = invoice.total();
        revenue += total;
        *customers.entry(&invoice.customer).or_insert(Decimal::ZERO) += total;
    }
    let mut best: Vec<_> = customers.into_iter().collect();
    best.sort_by(|a, b| b.1.cmp(&a.1));
    for (customer, total) in best.iter().take(5) {
        println!("{customer}: {total}");
    }
    let share = (revenue / Decimal::from(invoices.len())).round_dp(4);
    println!("{revenue} in {} invoices, {share} each", invoices.len());
}
