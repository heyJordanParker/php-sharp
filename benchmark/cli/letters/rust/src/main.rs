use std::collections::HashMap;

fn main() {
    let text = "The quick brown fox jumps over the lazy dog and runs away from the angry bear ".repeat(400);
    let mut counts: HashMap<char, i64> = HashMap::new();
    let mut order: Vec<char> = Vec::new();
    for letter in text.to_lowercase().chars() {
        if letter.is_alphabetic() {
            *counts.entry(letter).or_insert_with(|| {
                order.push(letter);
                0
            }) += 1;
        }
    }
    let mut palindromes = 0;
    let mut titles = String::new();
    for word in text.trim().split(' ') {
        let back: String = word.chars().rev().collect();
        if back.to_lowercase() == word.to_lowercase() {
            palindromes += 1;
        }
        let mut letters = word.chars();
        if let Some(first) = letters.next() {
            titles.extend(first.to_uppercase());
            titles.push_str(letters.as_str());
        }
        titles.push(' ');
    }
    order.sort_by(|a, b| counts[b].cmp(&counts[a]));
    let top: Vec<String> = order.iter().take(5).map(|letter| format!("{letter}{}", counts[letter])).collect();
    println!("{}", top.join(" "));
    println!("{palindromes} {} {}", titles.chars().count(), titles.replace("The", "A").chars().count());
}
