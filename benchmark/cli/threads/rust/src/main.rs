use rayon::prelude::*;

fn steps(from: i64) -> i64 {
    let (mut x, mut count) = (from, 0);
    while x != 1 {
        x = if x % 2 == 0 { x / 2 } else { x * 3 + 1 };
        count += 1;
    }

    count
}

fn main() {
    let numbers: Vec<i64> = (1..=500_000).collect();
    let counts: Vec<i64> = numbers.par_iter().map(|&x| steps(x)).collect();
    println!("{} {}", counts.iter().max().expect("a count"), counts.iter().sum::<i64>());
}
