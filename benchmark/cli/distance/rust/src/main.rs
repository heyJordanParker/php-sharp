use std::fmt::Write;

fn distance(one: &str, two: &str) -> i64 {
    let letters: Vec<char> = two.chars().collect();
    let mut row: Vec<i64> = (0..=letters.len() as i64).collect();
    for (line, letter) in one.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = line as i64 + 1;
        for i in 0..letters.len() {
            let above = row[i + 1];
            let replaced = diagonal + i64::from(letters[i] != letter);
            row[i + 1] = replaced.min(above.min(row[i]) + 1);
            diagonal = above;
        }
    }

    row[letters.len()]
}

fn main() {
    let mut words = Vec::new();
    let mut x = 42i64;
    for i in 0..300 {
        let mut word = String::new();
        for _ in 0..8 + i % 9 {
            x = x * 48271 % 2147483647;
            write!(word, "{}", x % 10).unwrap();
        }
        words.push(word);
    }
    let mut total = 0;
    for one in &words {
        for two in &words {
            total += distance(one, two);
        }
    }
    println!("{total}");
}
