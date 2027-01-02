use std::collections::HashMap;
use std::collections::HashSet;

fn main() {
    let mut seen: HashSet<String> = HashSet::new();
    let mut visits: HashMap<String, i64> = HashMap::new();
    let (mut x, mut y, mut random, mut again) = (0i64, 0i64, 41i64, 0);
    for _ in 0..20000 {
        random = random * 48271 % 2147483647;
        match random / 64 % 4 {
            0 => x += 1,
            1 => x -= 1,
            2 => y += 1,
            _ => y -= 1,
        }
        if seen.contains(&format!("{x},{y}")) {
            again += 1;
        } else {
            seen.insert(format!("{x},{y}"));
        }
        *visits.entry(format!("{}:{}", x / 10, y / 10)).or_insert(0) += 1;
    }
    println!("{} {} {} {}", seen.len(), again, visits.len(), visits.values().max().unwrap());
}
