use std::collections::HashMap;

#[derive(Default)]
struct Branch {
    next: HashMap<char, Branch>,
    words: usize,
    is_word: bool,
}

impl Branch {
    fn add(&mut self, word: &str) {
        let mut branch = self;
        branch.words += 1;
        for letter in word.chars() {
            branch = branch.next.entry(letter).or_default();
            branch.words += 1;
        }
        branch.is_word = true;
    }

    fn find(&self, start: &str) -> Option<&Branch> {
        let mut branch = self;
        for letter in start.chars() {
            branch = branch.next.get(&letter)?;
        }
        Some(branch)
    }

    fn under(&self, start: &str) -> Vec<String> {
        let mut found = Vec::new();
        if self.is_word {
            found.push(start.to_owned());
        }
        for (letter, branch) in &self.next {
            found.extend(branch.under(&format!("{start}{letter}")));
        }
        found
    }
}

fn word(seed: usize) -> String {
    let letters: Vec<char> = "abcdefghijklmnopqrstuvwxyz".chars().collect();
    let mut word = String::new();
    let mut rest = seed;
    while rest > 0 {
        word.push(letters[rest % 26]);
        rest /= 26;
    }
    word
}

fn main() {
    let mut root = Branch::default();
    let mut seed = 11;
    for _ in 0..60000 {
        seed = seed * 16807 % 2147483647;
        root.add(&word(seed % 9000000));
    }
    let (mut reached, mut length) = (0, 0);
    for index in 1..3000 {
        let start = word(index);
        if let Some(branch) = root.find(&start) {
            reached += branch.words;
            length += branch.under(&start).iter().map(String::len).sum::<usize>();
        }
    }
    println!("{} {reached} {length}", root.words);
}
