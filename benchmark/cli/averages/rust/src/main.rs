fn deviation(values: &[f64]) -> f64 {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    (values.iter().map(|value| (value - mean) * (value - mean)).sum::<f64>() / values.len() as f64).sqrt()
}

fn main() {
    let mut x = 23i64;
    let (mut sum, mut least) = (0.0, 1000.0);
    for _ in 0..800 {
        let mut values = Vec::new();
        for _ in 0..50 {
            x = x * 48271 % 2147483647;
            values.push((x % 10000) as f64 / 100.0);
        }
        let deviation = deviation(&values);
        let mut sorted = values.clone();
        sorted.sort_by(f64::total_cmp);
        sum += deviation + (sorted[24] + sorted[25]) / 2.0;
        least = if deviation < least { deviation } else { least };
    }
    println!("{} {}", (sum * 10000.0).round() / 10000.0, (least * 10000.0).round() / 10000.0);
}
