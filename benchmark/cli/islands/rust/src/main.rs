use std::collections::HashSet;

fn size(rows: &[String], start: usize) -> usize {
    let width = rows[0].len();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut count = 0;
    let mut waiting = vec![start];
    while let Some(at) = waiting.pop() {
        let (y, x) = (at / width, at % width);
        if !seen.insert(at) || &rows[y][x..x + 1] != "#" {
            continue;
        }
        count += 1;
        if y > 0 {
            waiting.push(at - width);
        }
        if y < rows.len() - 1 {
            waiting.push(at + width);
        }
        if x > 0 {
            waiting.push(at - 1);
        }
        if x < width - 1 {
            waiting.push(at + 1);
        }
    }
    count
}

fn main() {
    let mut random = 5i64;
    let mut rows = Vec::new();
    for _ in 0..50 {
        let mut row = String::new();
        for _ in 0..60 {
            random = random * 48271 % 2147483647;
            row.push(if random / 16 % 5 < 3 { '#' } else { '.' });
        }
        rows.push(row);
    }
    let (mut largest, mut sum) = (0, 0);
    for at in (0..3000).step_by(31) {
        let size = size(&rows, at);
        sum += size;
        largest = largest.max(size);
    }
    println!("{sum} {largest}");
}
