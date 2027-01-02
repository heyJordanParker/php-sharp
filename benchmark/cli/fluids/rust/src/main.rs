fn spread(cells: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let mut next = Vec::new();
    for y in 0..cells.len() {
        let mut row = Vec::new();
        for x in 0..cells[y].len() {
            let is_edge = y == 0 || x == 0 || y == cells.len() - 1 || x == cells[y].len() - 1;
            row.push(if is_edge {
                cells[y][x]
            } else {
                (cells[y - 1][x] + cells[y + 1][x] + cells[y][x - 1] + cells[y][x + 1]) * 0.25
            });
        }
        next.push(row);
    }
    next
}

fn main() {
    let mut cells: Vec<Vec<f64>> = (0..60)
        .map(|y| (0..60).map(|x| if y == 0 { 100.0 } else if x == 0 { 50.0 } else { 0.0 }).collect())
        .collect();
    for _ in 0..300 {
        cells = spread(&cells);
    }
    let sum: f64 = cells.iter().map(|row| row.iter().sum::<f64>()).sum();
    println!("{}", (sum * 10000.0).round() / 10000.0);
}
