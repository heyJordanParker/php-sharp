use rust_decimal::Decimal;
use rust_decimal::RoundingStrategy;

fn main() {
    let mut total = Decimal::from(0);
    let rate: Decimal = "0.19".parse().unwrap();
    for i in 0..40000i64 {
        let price: Decimal = format!("{}.{}", i % 500, i % 90 + 10).parse().unwrap();
        let line = price * Decimal::from(i % 7 + 1);
        let tax = (line * rate).round_dp_with_strategy(2, RoundingStrategy::MidpointNearestEven);
        total = total + line + tax;
    }
    println!("{total}");
}
