use std::collections::HashSet;

fn main() {
    let mut squares: HashSet<i64> = HashSet::new();
    for i in 0..1_000_000i64 {
        squares.insert((i * i) % 100_003);
    }
    let mut hits: i64 = 0;
    for j in 0..200_000i64 {
        if squares.contains(&j) {
            hits += 1;
        }
    }
    println!("{} {}", squares.len(), hits);
}
