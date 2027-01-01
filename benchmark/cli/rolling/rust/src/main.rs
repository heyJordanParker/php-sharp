fn main() {
    let mut x = 61i64;
    let values: Vec<f64> = (0..20000)
        .map(|_| {
            x = x * 48271 % 2147483647;
            (x % 10000) as f64 / 100.0
        })
        .collect();
    let mut told = 0.0;
    for width in [5usize, 20, 50] {
        let (mut sum, mut squares) = (0.0, 0.0);
        let mut means = Vec::new();
        for i in 0..values.len() {
            sum += values[i];
            squares += values[i] * values[i];
            if i >= width {
                sum -= values[i - width];
                squares -= values[i - width] * values[i - width];
            }
            if i >= width - 1 {
                let mean = sum / width as f64;
                means.push(mean);
                told += (squares / width as f64 - mean * mean) * 0.001;
            }
        }
        let high = means.iter().copied().fold(means[0], |high, mean| if mean > high { mean } else { high });
        let low = means.iter().copied().fold(means[0], |low, mean| if mean < low { mean } else { low });
        told += high - low;
    }
    println!("{}", (told * 1000.0) as i64);
}
