use std::collections::HashMap;
use std::fmt::Write;

fn main() {
    let mut text = String::new();
    for i in 0..20000 {
        if i % 11 == 0 {
            writeln!(text, "[part {i}]").unwrap();
        } else if i % 13 == 0 {
            writeln!(text, "bad line {i}").unwrap();
        } else {
            writeln!(text, "  name{} = {}  ", i % 50, i * 3).unwrap();
        }
    }
    let mut part = String::new();
    let mut sum = 0i64;
    let mut bad = 0;
    let mut values: HashMap<String, i64> = HashMap::new();
    for line in text.split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            part = trimmed[1..trimmed.len() - 1].to_string();
            continue;
        }
        let Some(at) = trimmed.find('=') else {
            bad += 1;
            continue;
        };
        let name = trimmed[..at].trim();
        match trimmed[at + 1..].trim().parse::<i64>() {
            Ok(value) => {
                values.insert(format!("{part}.{name}"), value);
                sum = (sum + value) % 1000000007;
            }
            Err(_) => bad += 1,
        }
    }
    println!("{} {sum} {bad}", values.len());
}
