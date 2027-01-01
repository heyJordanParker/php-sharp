fn tried(board: &mut [i64], at: i64, left: i64, moves: &[i64]) -> i64 {
    if left == 0 {
        return 1;
    }
    let mut found = 0;
    for step in moves {
        let next = at + step;
        if next >= 0 && next < board.len() as i64 && board[next as usize] == 0 {
            board[next as usize] = 1;
            found += tried(board, next, left - 1, moves);
            board[next as usize] = 0;
        }
    }
    found
}

fn main() {
    let mut board: Vec<i64> = Vec::new();
    for row in 0..9 {
        for column in 0..10 {
            board.push(if row > 1 && row < 7 && column > 1 && column < 7 { 0 } else { 1 });
        }
    }
    let moves = vec![-21, -19, -12, -8, 8, 12, 19, 21];
    board[44] = 1;
    println!("{}", tried(&mut board, 44, 11, &moves));
}
