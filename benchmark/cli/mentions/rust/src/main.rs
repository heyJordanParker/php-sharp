use std::collections::HashMap;

use regex::Regex;

fn posts(count: usize) -> String {
    let names = ["ada", "grace.h", "linus", "margaret_h", "ken"];
    let tags = ["release", "bug-fix", "design", "till"];
    let mut posts = Vec::new();
    let mut seed = 19usize;
    for _ in 0..count {
        seed = seed * 16807 % 2147483647;
        posts.push(format!(
            "[2026-{:02}-{:02}] @{} wrote to {}@example.com about #{} and #{}: see order {}.",
            seed % 12 + 1,
            seed % 28 + 1,
            names[seed % 5],
            names[seed / 8 % 5],
            tags[seed / 64 % 4],
            tags[seed / 512 % 4],
            seed % 9000
        ));
    }
    posts.join("\n")
}

fn main() {
    let text = posts(8000);
    let mut order = Vec::new();
    let mut tags: HashMap<String, i64> = HashMap::new();
    for found in Regex::new("#([a-z]+(?:-[a-z]+)*)").unwrap().captures_iter(&text) {
        let tag = found[1].to_string();
        if !tags.contains_key(&tag) {
            order.push(tag.clone());
        }
        *tags.entry(tag).or_default() += 1;
    }
    for tag in order {
        println!("{tag} {}", tags[&tag]);
    }
    let mut months: HashMap<String, i64> = HashMap::new();
    let day = Regex::new(r"(?m)^\[(?<year>\d{4})-(?<month>\d{2})-\d{2}\] @(?<name>[\w.]+)").unwrap();
    for found in day.captures_iter(&text) {
        *months.entry(format!("{} in {}", &found["name"], &found["month"])).or_default() += 1;
    }
    let mut keys: Vec<&String> = months.keys().collect();
    keys.sort();
    let first: Vec<&str> = keys.iter().take(3).map(|key| key.as_str()).collect();
    println!("{} {}", months.len(), first.join(", "));
    let hidden = Regex::new(r"([\w.]+)@([\w.]+\w)").unwrap().replace_all(&text, "<$2>").into_owned();
    println!("{}", hidden.chars().take(100).collect::<String>());
    let orders: i64 = Regex::new(r"order (\d+)")
        .unwrap()
        .captures_iter(&hidden)
        .map(|found| found[1].parse::<i64>().unwrap())
        .sum();
    println!("{orders} {}", Regex::new(r"[\s,.:]+").unwrap().split(&text).count());
}
