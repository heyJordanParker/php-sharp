use std::collections::HashSet;

fn main() {
    let words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"];
    let mut x = 53i64;
    let mut sum = 0;
    for _ in 0..400 {
        let mut seen: HashSet<String> = HashSet::new();
        let mut order: Vec<String> = Vec::new();
        for _ in 0..100 {
            x = x * 48271 % 2147483647;
            let word = format!("{}-{}", words[(x % 8) as usize], x / 8 % 12);
            if !seen.contains(&word) {
                seen.insert(word.clone());
                order.push(word);
            }
        }
        let kept: Vec<&String> = order.iter().filter(|word| word.starts_with('a') || word.ends_with('1')).collect();
        sum = (sum * 31 + seen.len() as i64 + kept.len() as i64 * 3 + kept.first().map_or(0, |word| word.len() as i64))
            % 1000003;
    }
    println!("{sum}");
}
