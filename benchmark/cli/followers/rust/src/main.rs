use std::collections::HashMap;

fn main() {
    let words = ["red", "green", "blue", "dark", "light", "old", "new", "small", "large", "cold", "warm", "wet"];
    let mut follows: HashMap<&str, (Vec<&str>, HashMap<&str, i64>)> = HashMap::new();
    let mut x = 9i64;
    let mut before = "old";
    for _ in 0..40000 {
        x = x * 48271 % 2147483647;
        let word = words[x as usize % words.len()];
        let (order, counts) = follows.entry(before).or_default();
        let count = counts.entry(word).or_insert(0);
        if *count == 0 {
            order.push(word);
        }
        *count += 1;
        before = word;
    }
    let mut sum = 0i64;
    for word in words {
        let mut most = 0;
        let mut best = "";
        if let Some((order, counts)) = follows.get(word) {
            for other in order {
                if counts[other] > most {
                    most = counts[other];
                    best = other;
                }
            }
        }
        sum = (sum * 31 + most) % 1000000007;
        println!("{word:<8}{best:>8}{most:>6}");
    }
    println!("{sum} {}", follows.len());
}
