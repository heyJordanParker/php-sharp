use std::collections::HashSet;

fn main() {
    let mut x = 97i64;
    let mut sum = 0;
    for _ in 0..60 {
        let (mut one, mut two) = (HashSet::new(), HashSet::new());
        for _ in 0..500 {
            x = x * 48271 % 2147483647;
            one.insert(x % 900);
            two.insert(x / 900 % 900);
        }
        let both: HashSet<i64> = one.intersection(&two).copied().collect();
        let either: HashSet<i64> = one.union(&two).copied().collect();
        let only: i64 = either.iter().filter(|value| !both.contains(value)).sum();
        sum = (sum * 31 + both.len() as i64 * 1000 + either.len() as i64 + only) % 1000003;
    }
    println!("{sum}");
}
