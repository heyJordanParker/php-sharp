use std::collections::VecDeque;

fn reached(walls: &[Vec<bool>], wide: i64) -> i64 {
    let mut seen = walls.to_vec();
    let mut queue = VecDeque::from([(0i64, 0i64, 0i64)]);
    let mut sum = 0;
    while let Some((row, column, steps)) = queue.pop_front() {
        sum += steps;
        for (down, across) in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
            let (down, across) = (row + down, column + across);
            if down < 0 || across < 0 || down >= wide || across >= wide || seen[down as usize][across as usize] {
                continue;
            }
            seen[down as usize][across as usize] = true;
            queue.push_back((down, across, steps + 1));
        }
    }
    sum
}

fn main() {
    let wide = 151;
    let mut sum = 0;
    for round in 0..6 {
        let mut walls = Vec::new();
        let mut x = 31 + round;
        for row in 0..wide {
            let mut line = Vec::new();
            for column in 0..wide {
                x = x * 48271 % 2147483647i64;
                line.push(x % 10 < 3 && row + column > 2);
            }
            walls.push(line);
        }
        sum += reached(&walls, wide);
    }
    println!("{sum}");
}
