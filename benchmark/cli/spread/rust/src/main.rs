fn main() {
    let mut values: Vec<f64> = Vec::new();
    let mut x = 29i64;
    for _ in 0..200000 {
        x = x * 48271 % 2147483647;
        values.push((x % 100000) as f64 / 7.0);
    }
    let count = values.len();
    let mean = values.iter().sum::<f64>() / count as f64;
    let spread = (values.iter().map(|value| (value - mean) * (value - mean)).sum::<f64>() / count as f64).sqrt();
    let mut ordered = values.clone();
    ordered.sort_by(f64::total_cmp);
    let middle = (ordered[count / 2 - 1] + ordered[count / 2]) / 2.0;
    let high = ordered[count * 95 / 100];
    let near = values.iter().filter(|&&value| value > mean - spread && value < mean + spread).count();
    let largest = values.iter().copied().fold(f64::MIN, f64::max) - values.iter().copied().fold(f64::MAX, f64::min);
    let round = |value: f64| (value * 1e3).round() / 1e3;
    println!("{} {} {} {} {near} {}", round(mean), round(spread), round(middle), round(high), round(largest));
}
