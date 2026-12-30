fn filled(size: usize, seed: f64) -> Vec<Vec<f64>> {
    (0..size)
        .map(|row| (0..size).map(|column| seed * (row as f64 - column as f64) * (row + column) as f64).collect())
        .collect()
}

fn product(left: &[Vec<f64>], right: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let size = left.len();
    left.iter()
        .map(|row| {
            let mut cells = vec![0.0; size];
            for (by, other) in row.iter().zip(right) {
                for (cell, value) in cells.iter_mut().zip(other) {
                    *cell += by * value;
                }
            }
            cells
        })
        .collect()
}

fn main() {
    let size = 700;
    let seed = 1.0 / size as f64 / size as f64;
    let found = product(&filled(size, seed), &filled(size, seed));
    println!("{}", (found[size / 2][size / 2] * 1000000.0) as i64);
}
