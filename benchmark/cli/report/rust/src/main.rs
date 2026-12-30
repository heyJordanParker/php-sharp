use std::collections::HashMap;
use std::fmt::Write;

fn main() {
    let lines: Vec<String> = (0..200_000i64)
        .map(|i| format!("{i},customer {},{}/{}/2026,{}", i * 7 % 1000, i % 28 + 1, i % 12 + 1, i % 500))
        .collect();
    let text = lines.join("\n");
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut totals: Vec<(String, i64)> = Vec::new();
    for line in text.split('\n') {
        let cells: Vec<&str> = line.split(',').collect();
        let name = cells[1].to_uppercase();
        let amount = cells[3].parse::<i64>().unwrap_or(0);
        match places.get(&name) {
            Some(&place) => totals[place].1 += amount,
            None => {
                places.insert(name.clone(), totals.len());
                totals.push((name, amount));
            }
        }
    }
    let mut written = String::new();
    for (name, total) in &totals {
        writeln!(written, "{name:<20}|{total:>10}").unwrap();
    }
    println!("{} {}", written.chars().count(), totals.len());
    println!("{}", written.chars().take(31).collect::<String>());
}
