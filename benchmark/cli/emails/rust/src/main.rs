use std::collections::HashMap;

fn normal(address: &str) -> String {
    let (name, domain) = address.trim().split_once('@').unwrap();
    let plain = name.split('+').next().unwrap();
    format!("{}@{}", plain.replace('.', "").to_lowercase(), domain.to_lowercase())
}

fn main() {
    let domains = ["Example.com", "mail.example.org", "post.test"];
    let mut counts: HashMap<String, i64> = HashMap::new();
    for at in 0..12000 {
        let person = at * 7919 % 900;
        let tag = if at % 3 == 0 { format!("+list{}", at % 5) } else { String::new() };
        let name = if at % 2 == 0 { format!("first.last{person}") } else { format!("First.Last{person}") };
        let address = normal(&format!(" {name}{tag}@{} ", domains[person % 3]));
        *counts.entry(address).or_insert(0) += 1;
    }
    let most = counts.values().max().unwrap();
    let sum: usize = counts.keys().map(|address| address.len()).sum();
    println!("{} {} {}", counts.len(), most, sum);
}
