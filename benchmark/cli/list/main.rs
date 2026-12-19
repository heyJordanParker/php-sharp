fn main() {
    let mut numbers: Vec<i64> = Vec::new();
    for i in 0..1_000_000i64 {
        numbers.push((i * 7919) % 100_003);
    }
    let mut sorted: Vec<i64> = numbers.into_iter().filter(|n| n % 2 == 0).map(|n| n * 3).collect();
    sorted.sort();
    let total: i64 = sorted.iter().sum();
    println!("{} {} {} {}", sorted.len(), total, sorted[0], sorted[sorted.len() - 1]);
}
