fn fits(cells: &[i64], at: usize, digit: i64) -> bool {
    let (row, column) = (at / 9, at % 9);
    for i in 0..9 {
        if cells[row * 9 + i] == digit || cells[i * 9 + column] == digit {
            return false;
        }
        if cells[(row / 3 * 3 + i / 3) * 9 + column / 3 * 3 + i % 3] == digit {
            return false;
        }
    }
    true
}

fn solve(cells: &mut Vec<i64>, from: usize) -> bool {
    let mut at = from;
    while at < 81 && cells[at] != 0 {
        at += 1;
    }
    if at == 81 {
        return true;
    }
    for digit in 1..=9 {
        if fits(cells, at, digit) {
            cells[at] = digit;
            if solve(cells, at + 1) {
                return true;
            }
        }
    }
    cells[at] = 0;
    false
}

fn main() {
    let puzzle = "530070000600195000098000060800060003400803001700020006060000280000419005000080079";
    let hard = "000000907000420180000705026100904000050000040000507009920108000034059000507000000";
    let mut sum = 0;
    for round in 0..240 {
        let text = if round < 200 { puzzle } else { hard };
        let mut cells: Vec<i64> = text.bytes().map(|digit| i64::from(digit) - 48).collect();
        solve(&mut cells, 0);
        sum += cells[round % 81];
    }
    println!("{sum}");
}
