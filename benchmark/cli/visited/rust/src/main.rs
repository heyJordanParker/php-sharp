use std::collections::HashSet;

fn main() {
    let mut seen: HashSet<String> = HashSet::new();
    let (mut x, mut y) = (0i64, 0i64);
    let mut turn = 9i64;
    let mut repeats = 0;
    for _ in 0..200000 {
        turn = turn * 48271 % 2147483647;
        match turn % 4 {
            0 => x += 1,
            1 => x -= 1,
            2 => y += 1,
            _ => y -= 1,
        }
        if !seen.insert(format!("{x},{y}")) {
            repeats += 1;
        }
    }
    println!("{} {repeats} {x} {y}", seen.len());
}
