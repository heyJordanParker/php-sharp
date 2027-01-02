use std::collections::HashSet;

fn swapped(text: &str) -> String {
    text.chars()
        .map(|letter| if letter.is_ascii_lowercase() { letter.to_ascii_uppercase() } else { letter.to_ascii_lowercase() })
        .collect()
}

fn is_pangram(text: &str) -> bool {
    let mut seen = HashSet::new();
    for letter in text.to_lowercase().chars() {
        if letter.is_alphabetic() {
            seen.insert(letter);
        }
    }
    seen.len() == 26
}

fn main() {
    let texts = [
        "The Quick Brown Fox Jumps Over The Lazy Dog",
        "Pack my box with five dozen liquor jugs",
        "Hello World, this is NOT one of them",
        "Sphinx of black quartz, judge my vow",
    ];
    let (mut pangrams, mut length) = (0, 0);
    let mut last = String::new();
    for turn in 0..3000 {
        let text = texts[turn % texts.len()];
        if is_pangram(text) {
            pangrams += 1;
        }
        last = swapped(text);
        length += last.chars().count();
    }
    println!("{pangrams} {length} {last}");
}
