use std::collections::HashMap;

fn main() {
    let mut parts = Vec::new();
    let mut x = 17i64;
    for _ in 0..40000 {
        x = x * 48271 % 2147483647;
        parts.push(["the", "river", "ran", "under", "a", "stone", "bridge", "and", "over", "moss"][(x % 10) as usize]);
    }
    let text = parts.join(" ");
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for i in 0..text.len() - 3 {
        *counts.entry(&text[i..i + 4]).or_insert(0) += 1;
    }
    let mut common: Vec<&str> = counts.keys().copied().collect();
    common.sort_by(|a, b| counts[b].cmp(&counts[a]).then_with(|| a.cmp(b)));
    for gram in &common[..10] {
        println!("{gram}: {}", counts[gram]);
    }
    println!("{}", common.len());
}
