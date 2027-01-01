use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
enum Suit {
    Clubs,
    Diamonds,
    Hearts,
    Spades,
}

#[derive(Clone, Copy)]
struct Card {
    rank: i64,
    suit: Suit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Rank {
    HighCard,
    Pair,
    TwoPairs,
    Three,
    Straight,
    Flush,
    FullHouse,
    Four,
    StraightFlush,
}

struct Hand {
    cards: Vec<Card>,
}

impl Hand {
    fn rank(&self) -> Rank {
        let mut groups: HashMap<i64, Vec<Card>> = HashMap::new();
        for card in &self.cards {
            groups.entry(card.rank).or_default().push(*card);
        }
        let mut counts: Vec<usize> = groups.values().map(Vec::len).collect();
        counts.sort_by(|one, other| other.cmp(one));
        let is_flush = self.cards.iter().all(|card| card.suit == self.cards[0].suit);
        let is_straight = self.is_straight();
        match () {
            () if is_flush && is_straight => Rank::StraightFlush,
            () if counts[0] == 4 => Rank::Four,
            () if counts[0] == 3 && counts[1] == 2 => Rank::FullHouse,
            () if is_flush => Rank::Flush,
            () if is_straight => Rank::Straight,
            () if counts[0] == 3 => Rank::Three,
            () if counts[0] == 2 && counts[1] == 2 => Rank::TwoPairs,
            () if counts[0] == 2 => Rank::Pair,
            () => Rank::HighCard,
        }
    }

    fn is_straight(&self) -> bool {
        let mut ranks: Vec<i64> = self.cards.iter().map(|card| card.rank).collect();
        ranks.sort();
        ranks.windows(2).all(|pair| pair[1] == pair[0] + 1)
    }
}

struct Deck {
    cards: Vec<Card>,
    seed: usize,
}

impl Deck {
    fn new() -> Self {
        let mut cards = Vec::new();
        for suit in [Suit::Clubs, Suit::Diamonds, Suit::Hearts, Suit::Spades] {
            for rank in 2..=14 {
                cards.push(Card { rank, suit });
            }
        }
        Self { cards, seed: 7 }
    }

    fn shuffle(&mut self) {
        for index in (1..self.cards.len()).rev() {
            self.seed = self.seed * 16807 % 2147483647;
            self.cards.swap(index, self.seed % (index + 1));
        }
    }

    fn deal(&self) -> Vec<Hand> {
        self.cards[..50].chunks(5).map(|cards| Hand { cards: cards.to_vec() }).collect()
    }
}

fn main() {
    let mut deck = Deck::new();
    let mut found: HashMap<Rank, usize> = HashMap::new();
    for _ in 0..5000 {
        deck.shuffle();
        for hand in deck.deal() {
            *found.entry(hand.rank()).or_default() += 1;
        }
    }
    for rank in [
        Rank::HighCard,
        Rank::Pair,
        Rank::TwoPairs,
        Rank::Three,
        Rank::Straight,
        Rank::Flush,
        Rank::FullHouse,
        Rank::Four,
        Rank::StraightFlush,
    ] {
        println!("{rank:?} {}", found.get(&rank).copied().unwrap_or_default());
    }
}
