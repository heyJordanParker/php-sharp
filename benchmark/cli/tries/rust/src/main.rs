use std::collections::HashMap;

#[derive(Default)]
struct Branch {
    below: HashMap<char, Branch>,
    words: i64,
}

impl Branch {
    fn add(&mut self, word: &str) {
        let mut at = self;
        at.words += 1;
        for letter in word.chars() {
            at = at.below.entry(letter).or_default();
            at.words += 1;
        }
    }

    fn count_of(&self, start: &str) -> i64 {
        let mut at = self;
        for letter in start.chars() {
            match at.below.get(&letter) {
                Some(next) => at = next,
                None => return 0,
            }
        }
        at.words
    }
}

fn main() {
    let mut root = Branch::default();
    let syllables = ["ba", "co", "di", "fu", "ga", "ho"];
    for at in 0..900 {
        root.add(&format!("{}{}{}{}", syllables[at % 6], syllables[at / 6 % 6], syllables[at / 36 % 6], at % 5));
    }
    let (mut found, mut matches) = (0, 0);
    for at in 0..6000 {
        let last = if at % 3 == 0 { syllables[at % 4] } else { "" };
        let word = format!("{}{}{}", syllables[at % 6], syllables[at / 5 % 6], last);
        matches += root.count_of(&word);
        if root.count_of(&format!("{word}ba1")) > 0 {
            found += 1;
        }
    }
    println!("{found} {matches}");
}
