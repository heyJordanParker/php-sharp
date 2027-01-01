use std::collections::HashMap;

fn swapped(board: &str, from: usize, to: usize) -> String {
    let (low, high) = if from < to { (from, to) } else { (to, from) };

    [&board[..low], &board[high..=high], &board[low + 1..high], &board[low..=low], &board[high + 1..]].concat()
}

fn main() {
    let start = "867254301".to_string();
    let mut seen: HashMap<String, i64> = HashMap::new();
    seen.insert(start.clone(), 0);
    let mut queue = vec![start];
    let mut at = 0;
    while at < queue.len() {
        let board = queue[at].clone();
        let steps = seen[&board];
        let gap = board.find('0').unwrap_or(0) as i64;
        for step in [-3i64, 3, -1, 1] {
            let to = gap + step;
            if !(0..=8).contains(&to) || (step == 1 || step == -1) && to / 3 != gap / 3 {
                continue;
            }
            let next = swapped(&board, gap as usize, to as usize);
            if !seen.contains_key(&next) {
                seen.insert(next.clone(), steps + 1);
                queue.push(next);
            }
        }
        at += 1;
    }
    let last = &queue[queue.len() - 1];
    println!("{} {} {} {}", queue.len(), last, seen[last], seen.get("123456780").copied().unwrap_or(-1));
}
