use std::collections::HashMap;

fn main() {
    let mut lines = Vec::new();
    let mut x = 13i64;
    for i in 0..40000 {
        x = x * 48271 % 2147483647;
        let shop = ["north", "south", "east", "west", "centre"][(x % 5) as usize];
        let good = ["apples", "pears", "plums"][(x / 7 % 3) as usize];
        lines.push(format!("{i},{shop},{good},{},{}.{}", x % 90 + 1, x % 1000, x % 90 + 10));
    }
    let text = lines.join("\n");
    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut sums: HashMap<String, f64> = HashMap::new();
    for line in text.split('\n') {
        let cells: Vec<&str> = line.split(',').collect();
        let key = format!("{}/{}", cells[1], cells[2]);
        *counts.entry(key.clone()).or_insert(0) += cells[3].parse::<i64>().unwrap_or(0);
        *sums.entry(key).or_insert(0.0) += cells[4].parse::<f64>().unwrap_or(0.0);
    }
    let mut keys: Vec<&String> = counts.keys().collect();
    keys.sort();
    for key in keys {
        println!("{key:<16} {:>8} {}", counts[key], sums[key] as i64);
    }
}
