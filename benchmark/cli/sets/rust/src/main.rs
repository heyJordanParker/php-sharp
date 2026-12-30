use std::collections::HashSet;

fn main() {
    let mut seen: HashSet<i64> = HashSet::new();
    let (mut x, mut steps) = (1i64, 0);
    for _ in 0..1_500_000 {
        x = x * 48271 % 2147483647;
        if seen.insert(x % 300_000) {
            steps += 1;
        }
    }
    let mut found = 0;
    for i in 0..1_500_000i64 {
        if seen.contains(&i) {
            found += 1;
        }
    }
    let mut names: HashSet<String> = HashSet::new();
    for i in 0..300_000 {
        names.insert(format!("user-{}", i * 31 % 50_000));
    }
    println!("{steps} {found} {} {}", names.len(), names.contains(&format!("user-{}", steps % 50_000)));
}
