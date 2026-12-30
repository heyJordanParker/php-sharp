fn cell(row: usize, column: usize) -> f64 {
    1.0 / ((row + column) * (row + column + 1) / 2 + row + 1) as f64
}

fn times(vector: &[f64], turned: bool) -> Vec<f64> {
    (0..vector.len())
        .map(|row| {
            let mut sum = 0.0;
            for (column, value) in vector.iter().enumerate() {
                sum += (if turned { cell(column, row) } else { cell(row, column) }) * value;
            }
            sum
        })
        .collect()
}

fn main() {
    let mut u = vec![1.0; 2000];
    let mut v = Vec::new();
    for _ in 0..10 {
        v = times(&times(&u, false), true);
        u = times(&times(&v, false), true);
    }
    let both: f64 = u.iter().zip(&v).map(|(u, v)| u * v).sum();
    let square: f64 = v.iter().map(|v| v * v).sum();
    println!("{}", ((both / square).sqrt() * 1000000000.0) as i64);
}
