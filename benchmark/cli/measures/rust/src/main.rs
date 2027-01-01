fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn spread(values: &[f64]) -> f64 {
    let middle = mean(values);
    (values.iter().map(|value| (value - middle) * (value - middle)).sum::<f64>() / values.len() as f64).sqrt()
}

fn slope(xs: &[f64], ys: &[f64]) -> f64 {
    let (x, y) = (mean(xs), mean(ys));
    let (mut over, mut under) = (0.0, 0.0);
    for (one, two) in xs.iter().zip(ys) {
        over += (one - x) * (two - y);
        under += (one - x) * (one - x);
    }
    over / under
}

fn main() {
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let mut x = 23i64;
    for i in 0..2000 {
        x = x * 48271 % 2147483647;
        xs.push(i as f64 * 0.5 + (x % 7) as f64);
        ys.push(i as f64 * 1.5 - (x % 11) as f64);
    }
    let mut sum = 0.0;
    for turn in 0..200 {
        xs[turn] += 1.0;
        sum += spread(&xs) + spread(&ys) * 0.5 + slope(&xs, &ys);
    }
    println!("{} {:.2}", sum as i64, mean(&xs));
}
