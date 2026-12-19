use std::collections::HashMap;

fn main() {
    let path = std::env::args().nth(1).expect("the word file's path");
    let text = std::fs::read_to_string(path).unwrap();
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for line in text.lines() {
        for word in line.split(' ') {
            *counts.entry(word).or_insert(0) += 1;
        }
    }
    let mut top: Vec<(&str, i64)> = counts.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    for (word, count) in top.iter().take(10) {
        println!("{} {}", word, count);
    }
}
