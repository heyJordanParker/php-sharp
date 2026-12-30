use std::collections::HashMap;
use std::fmt::Write;

fn format(value: f64) -> String {
    let text = format!("{value:.2}");
    let (whole, part) = text.split_once('.').expect("a point");
    let mut grouped = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{grouped}.{part}")
}

fn main() {
    let names = ["north", "south", "east", "west", "centre"];
    let mut text = String::new();
    for i in 0..40000usize {
        writeln!(text, "{i},{},{}.{},{}", names[i % 5], i * 7 % 1000, i % 90 + 10, if i % 3 == 0 { "yes" } else { "no" })
            .expect("a string takes it");
    }
    let mut totals: HashMap<&str, f64> = HashMap::new();
    let mut kept = 0;
    for line in text.split('\n') {
        if line.is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells[3].starts_with('y') {
            kept += 1;
        }
        *totals.entry(cells[1]).or_insert(0.0) += cells[2].parse::<f64>().expect("a number");
    }
    let mut keys: Vec<_> = totals.keys().copied().collect();
    keys.sort_unstable();
    for name in keys {
        println!("{name:<8}{:>14}", format(totals[name]));
    }
    println!("{kept}");
}
