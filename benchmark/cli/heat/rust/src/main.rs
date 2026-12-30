fn main() {
    let size = 400usize;
    let mut now: Vec<Vec<f64>> = (0..size)
        .map(|row| (0..size).map(|column| if row == 0 || column == size - 1 { 100.0 } else { 0.0 }).collect())
        .collect();
    for _ in 0..100 {
        let mut next: Vec<Vec<f64>> = Vec::new();
        next.push(now[0].clone());
        for row in 1..size - 1 {
            let mut line = vec![now[row][0]];
            for column in 1..size - 1 {
                line.push(
                    (now[row - 1][column] + now[row + 1][column] + now[row][column - 1] + now[row][column + 1]) * 0.25,
                );
            }
            line.push(now[row][size - 1]);
            next.push(line);
        }
        next.push(now[size - 1].clone());
        now = next;
    }
    let sum: f64 = now.iter().map(|line| line.iter().sum::<f64>()).sum();
    println!("{sum:.6}");
}
