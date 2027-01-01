use std::collections::HashMap;

struct Card {
    rank: i64,
    suit: i64,
}

fn worth(hand: &[Card]) -> usize {
    let mut counts: HashMap<i64, i64> = HashMap::new();
    for card in hand {
        *counts.entry(card.rank).or_insert(0) += 1;
    }
    let is_flush = hand.iter().all(|card| card.suit == hand[0].suit);
    let mut ranks: Vec<i64> = hand.iter().map(|card| card.rank).collect();
    ranks.sort();
    let is_straight = counts.len() == 5 && ranks[4] - ranks[0] == 4;
    let most = *counts.values().max().unwrap();
    match (most, counts.len()) {
        _ if is_flush && is_straight => 8,
        (4, _) => 7,
        (3, 2) => 6,
        (3, _) => 3,
        _ if is_flush => 5,
        _ if is_straight => 4,
        (2, 3) => 2,
        (2, _) => 1,
        _ => 0,
    }
}

fn main() {
    let mut x = 7i64;
    let mut found = [0i64; 9];
    for _ in 0..40000 {
        let mut hand: Vec<Card> = Vec::new();
        while hand.len() < 5 {
            x = x * 48271 % 2147483647;
            let card = Card { rank: x % 13, suit: x / 13 % 4 };
            if !hand.iter().any(|held| held.rank == card.rank && held.suit == card.suit) {
                hand.push(card);
            }
        }
        found[worth(&hand)] += 1;
    }
    println!("{}", found.map(|count| count.to_string()).join(" "));
}
