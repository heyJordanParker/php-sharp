use std::collections::BTreeMap;
use std::collections::HashMap;
use std::fmt::Write;

fn main() {
    let mut text = String::new();
    let mut x = 3i64;
    let names = ["north", "south", "east", "west"];
    for i in 0..8000 {
        x = x * 48271 % 2147483647;
        writeln!(text, "{i},{},{},{}", names[x as usize % 4], x % 500, x % 7).unwrap();
    }
    let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
    let mut sold: HashMap<i64, i64> = HashMap::new();
    let mut bad = 0;
    // The text ends with a line's end, after which PHP# gives one more line, which is empty.
    for line in text.split('\n') {
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() != 4 {
            bad += 1;
            continue;
        }
        let price: i64 = fields[2].parse().unwrap();
        let count: i64 = fields[3].parse().unwrap();
        *totals.entry(fields[1]).or_insert(0) += price * count;
        *sold.entry(count).or_insert(0) += 1;
    }
    for (name, total) in &totals {
        println!("{name}: {total}");
    }
    println!("{bad} {} {}", sold.len(), sold.get(&0).copied().unwrap_or(0));
}
