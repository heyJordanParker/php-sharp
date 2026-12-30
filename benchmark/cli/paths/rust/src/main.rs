use std::collections::VecDeque;

fn steps(grid: &[Vec<i64>], size: i64) -> i64 {
    let mut distances = vec![vec![-1i64; size as usize]; size as usize];
    distances[0][0] = 0;
    let mut waiting = VecDeque::from([(0i64, 0i64)]);
    let mut far = 0;
    while let Some((x, y)) = waiting.pop_front() {
        let next = distances[y as usize][x as usize] + 1;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (to_x, to_y) = (x + dx, y + dy);
            if to_x < 0 || to_y < 0 || to_x >= size || to_y >= size {
                continue;
            }
            let (column, row) = (to_x as usize, to_y as usize);
            if grid[row][column] == 1 || distances[row][column] >= 0 {
                continue;
            }
            distances[row][column] = next;
            far = far.max(next);
            waiting.push_back((to_x, to_y));
        }
    }
    far
}

fn main() {
    let size = 60i64;
    let mut total = 0;
    for round in 0..20 {
        let mut grid: Vec<Vec<i64>> = (0..size)
            .map(|y| (0..size).map(|x| i64::from((x * 7 + y * 13 + x * y + round) % 5 == 0)).collect())
            .collect();
        grid[0][0] = 0;
        total += steps(&grid, size);
    }
    println!("{total}");
}
