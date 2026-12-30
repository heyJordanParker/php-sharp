const LINES: [[usize; 3]; 8] = [[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 3, 6], [1, 4, 7], [2, 5, 8], [0, 4, 8], [2, 4, 6]];

fn wins(board: &[i64], player: i64) -> bool {
    LINES.iter().any(|line| line.iter().all(|&at| board[at] == player))
}

fn best(board: &[i64], player: i64) -> i64 {
    if wins(board, 3 - player) {
        return -1;
    }
    let mut most = -2;
    for at in 0..9 {
        if board[at] == 0 {
            let mut next = board.to_vec();
            next[at] = player;
            most = most.max(-best(&next, 3 - player));
        }
    }
    if most == -2 { 0 } else { most }
}

fn games(board: &[i64], player: i64) -> i64 {
    if wins(board, 3 - player) {
        return 1;
    }
    let mut found = 0;
    let mut moves = 0;
    for at in 0..9 {
        if board[at] == 0 {
            let mut next = board.to_vec();
            next[at] = player;
            moves += 1;
            if moves < 3 {
                found += games(&next, 3 - player);
            }
        }
    }
    if moves == 0 { 1 } else { found }
}

fn main() {
    let board = vec![0i64; 9];
    println!("{} {}", best(&board, 1), games(&board, 1));
}
