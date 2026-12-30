fn main() {
    let size = 140;
    let mut x = 3i64;
    let mut rows: Vec<Vec<f64>> = Vec::new();
    for row in 0..size {
        let mut values = Vec::new();
        for column in 0..=size {
            x = x * 48271 % 2147483647;
            values.push((x % 1000) as f64 / 100.0 + if row == column { 50.0 } else { 0.0 });
        }
        rows.push(values);
    }
    for at in 0..size {
        let mut best = at;
        for row in at + 1..size {
            if rows[row][at].abs() > rows[best][at].abs() {
                best = row;
            }
        }
        rows.swap(at, best);
        for row in at + 1..size {
            let by = rows[row][at] / rows[at][at];
            for column in at..=size {
                rows[row][column] -= by * rows[at][column];
            }
        }
    }
    let mut found = vec![0.0; size];
    for row in (0..size).rev() {
        let mut left = rows[row][size];
        for column in row + 1..size {
            left -= rows[row][column] * found[column];
        }
        found[row] = left / rows[row][row];
    }
    println!("{}", (found.iter().sum::<f64>() * 1e6).round() / 1e6);
}
