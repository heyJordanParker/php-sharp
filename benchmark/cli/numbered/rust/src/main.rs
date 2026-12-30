use std::collections::HashMap;

fn main() {
    let mut squares: HashMap<i64, i64> = HashMap::new();
    let mut x = 7i64;
    for i in 0..1000000i64 {
        x = x * 48271 % 2147483647;
        squares.insert(x, i);
    }
    let mut sum = 0i64;
    x = 7;
    for i in 0..1000000i64 {
        x = x * 48271 % 2147483647;
        sum = (sum + squares.get(&x).copied().unwrap_or(0) * (i % 5)) % 1000000007;
        sum += i64::from(squares.contains_key(&i));
    }
    println!("{} {sum}", squares.len());
}
