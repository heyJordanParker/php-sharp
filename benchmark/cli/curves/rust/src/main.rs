fn main() {
    let mut sum = 0.0f64;
    for i in 1..=200000 {
        let t = f64::from(i) / 1000.0;
        let near = t.atan() + (-t / 50.0).exp() * (t + 1.0).ln();
        sum += ((t / 200.0).tan() + near).clamp(-3.0, 3.0) + (t * 7.3).ceil() * 0.001 + (t * 1.7).floor() * 0.002;
        if sum.is_nan() || !sum.is_finite() {
            std::process::exit(1);
        }
    }
    let shown = format!("{sum:.6}");
    let (whole, parts) = shown.split_once('.').unwrap();
    let mut grouped = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    println!("{grouped}.{parts}");
}
