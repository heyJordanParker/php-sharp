fn main() {
    let size = 80;
    let flat = || vec![vec![0.0f64; size]; size];
    let (mut now, mut before) = (flat(), flat());
    now[size / 2][size / 2] = 100.0;
    for _ in 0..60 {
        let mut next = flat();
        for row in 1..size - 1 {
            for column in 1..size - 1 {
                let around = now[row - 1][column] + now[row + 1][column] + now[row][column - 1] + now[row][column + 1];
                next[row][column] = (around - 4.0 * now[row][column]) * 0.2 + 2.0 * now[row][column] - before[row][column];
            }
        }
        before = now;
        now = next;
    }
    let sum: f64 = now.iter().flatten().map(|value| value * value).sum();
    println!("{}", (sum * 1000000.0).round() / 1000000.0);
}
