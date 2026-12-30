use std::fmt::Write;

fn shifted(text: &str, by: u32) -> String {
    let mut changed = String::new();
    for letter in text.chars() {
        changed.push(match letter {
            'a'..='z' => moved(letter, 97, by),
            'A'..='Z' => moved(letter, 65, by),
            _ => letter,
        });
    }

    changed
}

fn moved(letter: char, first: u32, by: u32) -> char {
    char::from_u32(first + (letter as u32 - first + by) % 26).unwrap()
}

fn main() {
    let mut text = String::new();
    for i in 0..200 {
        write!(text, "The quick brown Fox number {i} jumps over the lazy Dog, again. ").unwrap();
    }
    for i in 0..60 {
        text = shifted(&text, i % 25 + 1);
    }
    println!("{} {}", text.chars().count(), text.chars().take(40).collect::<String>());
}
