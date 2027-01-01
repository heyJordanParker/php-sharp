fn turned(grid: &[Vec<i64>]) -> Vec<Vec<i64>> {
    let size = grid.len();
    (0..size).map(|row| (0..size).map(|column| grid[size - 1 - column][row]).collect()).collect()
}

fn spiral(grid: &[Vec<i64>]) -> Vec<i64> {
    let mut found = Vec::new();
    let (mut top, mut left) = (0i64, 0i64);
    let (mut bottom, mut right) = (grid.len() as i64 - 1, grid[0].len() as i64 - 1);
    while top <= bottom && left <= right {
        for at in left..=right {
            found.push(grid[top as usize][at as usize]);
        }
        top += 1;
        for at in top..=bottom {
            found.push(grid[at as usize][right as usize]);
        }
        right -= 1;
        if top <= bottom {
            for at in (left..=right).rev() {
                found.push(grid[bottom as usize][at as usize]);
            }
            bottom -= 1;
        }
        if left <= right {
            for at in (top..=bottom).rev() {
                found.push(grid[at as usize][left as usize]);
            }
            left += 1;
        }
    }
    found
}

fn main() {
    let mut grid: Vec<Vec<i64>> = (0..32).map(|row| (0..32).map(|column| row * 32 + column).collect()).collect();
    let mut sum = 0;
    for _ in 0..300 {
        grid = turned(&grid);
        for value in spiral(&grid).iter().step_by(7) {
            sum = (sum * 3 + value) % 1000003;
        }
    }
    println!("{sum} {}", grid[3][4]);
}
