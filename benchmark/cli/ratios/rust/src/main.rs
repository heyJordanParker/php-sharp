use std::collections::HashSet;

fn common(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn main() {
    let mut seen = HashSet::new();
    let (mut coprime, mut sum) = (0, 0);
    for over in 1..=900i64 {
        for under in over..=900 {
            let by = common(under, over);
            if by == 1 {
                coprime += 1;
            }
            sum += over / by + under / by;
            if under < 250 {
                seen.insert(over / by * 1000 + under / by);
            }
        }
    }
    println!("{coprime} {sum} {}", seen.len());
}
