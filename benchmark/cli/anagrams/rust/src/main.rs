use std::collections::HashMap;

fn word(seed: i64) -> String {
    let mut word = String::new();
    let mut left = seed;
    for _ in 0..5 {
        word.push((97 + (left % 9) as u8) as char);
        left /= 9;
    }
    word
}

fn main() {
    let mut groups: HashMap<String, Vec<String>> = HashMap::new();
    let mut x = 7i64;
    for _ in 0..40000 {
        x = x * 48271 % 2147483647;
        let word = word(x);
        let mut letters: Vec<char> = word.chars().collect();
        letters.sort();
        groups.entry(letters.into_iter().collect()).or_default().push(word);
    }
    let largest = groups.values().map(Vec::len).max().unwrap_or(0);
    let letters: usize = groups.keys().map(String::len).sum();
    println!("{} {largest} {letters}", groups.len());
}
