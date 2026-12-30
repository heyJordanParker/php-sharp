fn matrix(size: usize, seed: f64) -> Vec<Vec<f64>> {
    (0..size)
        .map(|i| (0..size).map(|j| seed * (i as f64 - j as f64) * (i + j) as f64).collect())
        .collect()
}

fn multiply(a: &[Vec<f64>], b: &[Vec<f64>]) -> Vec<Vec<f64>> {
    a.iter()
        .map(|left| {
            let mut row = vec![0.0; left.len()];
            for (by, right) in left.iter().zip(b) {
                for (sum, value) in row.iter_mut().zip(right) {
                    *sum += by * value;
                }
            }
            row
        })
        .collect()
}

fn main() {
    let size = 500;
    let seed = 1.0 / size as f64 / size as f64;
    let product = multiply(&matrix(size, seed), &matrix(size, seed));
    println!("{}", (product[size / 2][size / 2] * 1_000_000.0) as i64);
}
