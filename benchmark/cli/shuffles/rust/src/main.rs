use std::collections::HashSet;

fn main() {
    let mut cards: Vec<i64> = (0..52).collect();
    let mut x = 23i64;
    let mut sum = 0;
    for _ in 0..20000 {
        for i in (1..cards.len()).rev() {
            x = x * 48271 % 2147483647;
            let j = (x % (i as i64 + 1)) as usize;
            cards.swap(i, j);
        }
        let hand = &cards[..5];
        let suits: HashSet<i64> = hand.iter().map(|card| card / 13).collect();
        let ranks: HashSet<i64> = hand.iter().map(|card| card % 13).collect();
        sum += if suits.len() == 1 { 100 } else { 5 - ranks.len() as i64 };
    }
    println!("{sum}");
}
