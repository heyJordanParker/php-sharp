fn main() {
    let order = regex::Regex::new(r"^order-(\d+)-(\d+)$").unwrap();
    let mut matched: i64 = 0;
    let mut total: i64 = 0;
    for i in 0..200_000i64 {
        let text = if i % 3 == 0 { format!("refund-{}", i) } else { format!("order-{}-{}", i, i * 3) };
        if let Some(groups) = order.captures(&text) {
            matched += 1;
            total += groups[2].parse::<i64>().unwrap();
        }
    }
    println!("{} {}", matched, total);
}
