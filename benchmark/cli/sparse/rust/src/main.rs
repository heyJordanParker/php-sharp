use std::collections::HashMap;

fn made(size: i64, seed: i64) -> HashMap<i64, HashMap<i64, f64>> {
    let mut rows: HashMap<i64, HashMap<i64, f64>> = HashMap::new();
    let mut x = seed;
    for _ in 0..size * 8 {
        x = x * 48271 % 2147483647;
        let row = x % size;
        x = x * 48271 % 2147483647;
        rows.entry(row).or_default().insert(x % size, (x % 100) as f64 / 10.0);
    }
    rows
}

fn main() {
    let size = 1500;
    let (one, two) = (made(size, 11), made(size, 29));
    let (mut count, mut sum) = (0, 0.0);
    for (row, line) in &one {
        let mut made: HashMap<i64, f64> = HashMap::new();
        for (middle, value) in line {
            if let Some(other) = two.get(middle) {
                for (column, by) in other {
                    *made.entry(*column).or_insert(0.0) += value * by;
                }
            }
        }
        count += made.len();
        sum += made.get(row).copied().unwrap_or(0.0);
    }
    println!("{count} {}", sum as i64);
}
