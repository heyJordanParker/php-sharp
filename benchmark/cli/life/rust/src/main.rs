fn main() {
    let (width, height) = (256, 256);
    let mut x = 42i64;
    let mut grid: Vec<Vec<i64>> = Vec::new();
    for _ in 0..height {
        let mut cells = Vec::new();
        for _ in 0..width {
            x = (x * 1103515245 + 12345) % 2147483648;
            cells.push(i64::from(x / 65536 % 3 == 0));
        }
        grid.push(cells);
    }
    for _ in 0..100 {
        let mut next = Vec::new();
        for row in 0..height {
            let above = &grid[(row + height - 1) % height];
            let own = &grid[row];
            let below = &grid[(row + 1) % height];
            let mut cells = Vec::new();
            for column in 0..width {
                let left = (column + width - 1) % width;
                let right = (column + 1) % width;
                let near = above[left]
                    + above[column]
                    + above[right]
                    + own[left]
                    + own[right]
                    + below[left]
                    + below[column]
                    + below[right];
                cells.push(i64::from(near == 3 || near == 2 && own[column] == 1));
            }
            next.push(cells);
        }
        grid = next;
    }
    let alive: i64 = grid.iter().flatten().sum();
    println!("{alive}");
}
