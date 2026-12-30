fn grouped(digits: &str) -> String {
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn main() {
    let mut sum = 0;
    let mut last = String::new();
    for i in 0..40000i64 {
        let price = (i * 37 % 100000) as f64 / 7.0;
        let name = format!("item {}", i % 1000);
        let shown = format!("{price:.2}");
        let (whole, parts) = shown.split_once('.').unwrap();
        let shown = format!("{}.{parts}", grouped(whole));
        let count = grouped(&(i * 7919).to_string());
        last = format!("{name:<12}|{shown:>12}|{count:.>14}|{}", (price * 10.0).round() / 10.0);
        sum += last.len();
    }
    println!("{sum} {last}");
}
