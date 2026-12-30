use std::collections::HashMap;

#[derive(Default)]
struct Branch {
    next: HashMap<char, Branch>,
    words: usize,
    ends: bool,
}

impl Branch {
    fn add(&mut self, word: &str) {
        let mut at = self;
        for letter in word.chars() {
            at = at.next.entry(letter).or_default();
            at.words += 1;
        }
        at.ends = true;
    }

    fn starting_with(&self, start: &str) -> usize {
        let mut at = self;
        for letter in start.chars() {
            match at.next.get(&letter) {
                Some(next) => at = next,
                None => return 0,
            }
        }
        at.words
    }
}

fn word(seed: i64) -> String {
    let mut word = String::new();
    let mut left = seed;
    for _ in 0..6 {
        word.push((97 + (left % 12) as u8) as char);
        left /= 12;
    }
    word
}

fn main() {
    let mut root = Branch::default();
    let mut x = 1i64;
    for _ in 0..30000 {
        x = x * 48271 % 2147483647;
        root.add(&word(x));
    }
    let mut found = 0;
    for _ in 0..100000 {
        x = x * 48271 % 2147483647;
        found += root.starting_with(&word(x)[0..3]);
    }
    println!("{found}");
}
