use std::collections::HashMap;

fn main() {
    let cities = ["Oslo", "Lima", "Rome", "Bern"];
    let mut lines = vec!["id;name;amount;city".to_string()];
    let mut x = 31i64;
    for i in 0..1500 {
        x = x * 48271 % 2147483647;
        lines.push(format!("{i};item {};{};{}", x % 77, x % 9000 - 3000, cities[(x % 4) as usize]));
    }
    let text = lines.join("\n");
    let mut told = 0;
    for _ in 0..12 {
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut sums: Vec<(&str, i64)> = Vec::new();
        for line in text.split('\n').skip(1) {
            let parts: Vec<&str> = line.split(';').collect();
            let amount: i64 = parts[2].parse().unwrap();
            if amount > 0 && parts[1].ends_with('7') {
                let place = *places.entry(parts[3]).or_insert(sums.len());
                if place == sums.len() {
                    sums.push((parts[3], 0));
                }
                sums[place].1 += amount;
            }
        }
        for (city, sum) in &sums {
            told = (told * 31 + sum + city.len() as i64) % 1000003;
        }
    }
    println!("{told} {}", text.len());
}
