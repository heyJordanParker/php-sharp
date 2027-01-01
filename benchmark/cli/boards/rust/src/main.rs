fn main() {
    const SIZE: i64 = 24;
    let mut board = vec![vec!['.'; SIZE as usize]; SIZE as usize];
    let mut x = 29i64;
    let (mut moves, mut won) = (0, 0);
    for turn in 0..20000 {
        x = x * 48271 % 2147483647;
        let (row, column) = (x % SIZE, x / SIZE % SIZE);
        let sign = if turn % 2 == 0 { 'X' } else { 'O' };
        if board[row as usize][column as usize] == '.' {
            board[row as usize][column as usize] = sign;
            moves += 1;
            let mut longest = 0;
            for (down, right) in [(0, 1), (1, 0), (1, 1), (1, -1)] {
                let mut length = 1;
                for way in [1, -1] {
                    let (mut r, mut c) = (row + down * way, column + right * way);
                    while r >= 0 && r < SIZE && c >= 0 && c < SIZE && board[r as usize][c as usize] == sign {
                        length += 1;
                        r += down * way;
                        c += right * way;
                    }
                }
                longest = longest.max(length);
            }
            if longest >= 5 {
                won += 1;
                board[row as usize][column as usize] = '.';
            }
        } else if x % 3 == 0 {
            board[row as usize][column as usize] = '.';
        }
    }
    println!("{moves} {won} {}", board[7].iter().collect::<String>());
}
