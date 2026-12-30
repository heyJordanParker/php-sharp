use std::fmt::Write;

use regex::Regex;

fn main() {
    let mut text = String::new();
    for i in 0..3000 {
        write!(
            text,
            "user{i}@example{}.com wrote on 2024-0{}-1{}, order #{}; ",
            i % 7,
            i % 9 + 1,
            i % 10,
            i * 37
        )
        .unwrap();
    }
    let mail = Regex::new(r"([a-z0-9]+)@([a-z0-9]+)\.com").unwrap();
    let date = Regex::new(r"([0-9]{4})-([0-9]{2})-([0-9]{2})").unwrap();
    let order = Regex::new("#([0-9]+)").unwrap();
    let mut sum = 0;
    for _ in 0..5 {
        for found in mail.captures_iter(&text) {
            sum += found[1].len() + found[2].len();
        }
        for found in order.captures_iter(&text) {
            sum += found[1].parse::<usize>().unwrap() % 10;
        }
        sum += date.replace_all(&text, "$3.$2.$1").len();
    }
    for part in text.split("; ") {
        sum += usize::from(date.is_match(part));
    }
    println!("{sum}");
}
