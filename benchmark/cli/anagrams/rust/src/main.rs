use std::collections::HashMap;
use std::collections::HashSet;

fn words(count: usize) -> Vec<String> {
    let syllables = ["ta", "re", "no", "li", "sa", "mi", "co", "du", "ve", "na"];
    let mut seed = 33usize;
    (0..count)
        .map(|_| {
            seed = seed * 16807 % 2147483647;
            let end = if seed % 2 == 0 { "s" } else { "" };
            format!("{}{}{}{end}", syllables[seed % 10], syllables[seed % 7], syllables[seed % 9])
        })
        .collect()
}

fn letters(word: &str) -> String {
    let mut letters: Vec<char> = word.chars().collect();
    letters.sort_unstable();
    letters.into_iter().collect()
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

fn main() {
    let words = words(200000);
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<HashMap<String, i64>> = Vec::new();
    for word in &words {
        let place = *places.entry(letters(word)).or_insert_with(|| {
            groups.push(HashMap::new());
            groups.len() - 1
        });
        *groups[place].entry(word.clone()).or_default() += 1;
    }
    println!("{} groups", groups.len());
    groups.sort_by_key(|group| std::cmp::Reverse(group.len()));
    for group in groups.iter().take(5) {
        let mut words: Vec<&str> = group.keys().map(String::as_str).collect();
        words.sort_unstable();
        println!("{}", words.join(" "));
    }
    let unique: HashSet<&str> = words.iter().map(String::as_str).collect();
    let turned: HashSet<String> = words
        .iter()
        .filter(|word| unique.contains(word.chars().rev().collect::<String>().as_str()))
        .map(|word| capitalized(word))
        .collect();
    println!("{} {}", unique.len(), turned.len());
}
