use std::collections::HashMap;

fn main() {
    let mut names: HashMap<String, i64> = HashMap::new();
    let mut x = 7i64;
    for i in 0..300000i64 {
        x = x * 48271 % 2147483647;
        names.insert(format!("customer-{x}@example.com"), i);
    }
    let mut sum = 0i64;
    x = 7;
    for i in 0..300000i64 {
        x = x * 48271 % 2147483647;
        let name = format!("customer-{}@example.com", x + i % 2);
        sum = (sum + names.get(&name).copied().unwrap_or(1) * 7) % 1000000007;
    }
    println!("{} {sum}", names.len());
}
