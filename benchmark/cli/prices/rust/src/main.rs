use rust_decimal::{Decimal, RoundingStrategy};

fn main() {
    let prices: Vec<Decimal> =
        (0..1000i64).map(|i| format!("{}.{}", i * 7 % 300, i % 90 + 10).parse().expect("a price")).collect();
    let rate: Decimal = "0.21".parse().expect("a rate");
    let (mut total, mut taxes, mut dear) = (Decimal::ZERO, Decimal::ZERO, 0);
    let limit = Decimal::from(200);
    for _ in 0..200 {
        for price in &prices {
            let tax = (price * rate).round_dp_with_strategy(2, RoundingStrategy::MidpointNearestEven);
            taxes += tax;
            total = total + price + tax;
            if *price > limit {
                dear += 1;
            }
        }
    }
    println!("{total} {taxes} {dear}");
}
