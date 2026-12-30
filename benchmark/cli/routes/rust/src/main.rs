fn main() {
    let size = 700i64;
    let cells = (size * size) as usize;
    let mut x = 7i64;
    let cost: Vec<i64> = (0..cells)
        .map(|_| {
            x = x * 16807 % 2147483647;
            x % 9 + 1
        })
        .collect();
    let mut distance = vec![1_000_000_000i64; cells];
    let mut buckets: Vec<Vec<i64>> = vec![Vec::new(); 10];
    distance[0] = 0;
    buckets[0].push(0);
    let (mut current, mut empty) = (0i64, 0);
    while empty < 10 {
        let bucket = std::mem::take(&mut buckets[(current % 10) as usize]);
        if bucket.is_empty() {
            empty += 1;
            current += 1;
            continue;
        }
        empty = 0;
        for cell in bucket {
            if distance[cell as usize] != current {
                continue;
            }
            let (row, column) = (cell / size, cell % size);
            for (down, right) in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
                let (next_row, next_column) = (row + down, column + right);
                if next_row < 0 || next_column < 0 || next_row >= size || next_column >= size {
                    continue;
                }
                let next = next_row * size + next_column;
                let total = current + cost[next as usize];
                if total < distance[next as usize] {
                    distance[next as usize] = total;
                    buckets[(total % 10) as usize].push(next);
                }
            }
        }
        current += 1;
    }
    println!("{}", distance[cells - 1]);
}
