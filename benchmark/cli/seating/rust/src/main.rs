fn near(rows: &[Vec<char>], row: i64, seat: i64, taken: char) -> usize {
    let mut count = 0;
    for y in row - 1..=row + 1 {
        for x in seat - 1..=seat + 1 {
            if y >= 0
                && y < rows.len() as i64
                && x >= 0
                && x < rows[y as usize].len() as i64
                && (y != row || x != seat)
                && rows[y as usize][x as usize] == taken
            {
                count += 1;
            }
        }
    }
    count
}

fn main() {
    let mut rows: Vec<Vec<char>> =
        (0..30).map(|y| (0..30).map(|x| if (x * 7 + y * 3) % 5 == 0 { '.' } else { 'L' }).collect()).collect();
    let (mut turns, mut changes) = (0, 1);
    while changes > 0 && turns < 40 {
        changes = 0;
        turns += 1;
        let mut next = Vec::new();
        for y in 0..rows.len() {
            let mut row = Vec::new();
            for x in 0..rows[y].len() {
                let mark = rows[y][x];
                let count = near(&rows, y as i64, x as i64, '#');
                let now = match mark {
                    'L' if count == 0 => '#',
                    '#' if count >= 4 => 'L',
                    mark => mark,
                };
                changes += if now == mark { 0 } else { 1 };
                row.push(now);
            }
            next.push(row);
        }
        rows = next;
    }
    let sum: usize = rows.iter().map(|row| row.iter().filter(|mark| **mark == '#').count()).sum();
    println!("{turns} {sum}");
}
