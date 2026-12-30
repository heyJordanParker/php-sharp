fn main() {
    let mut numbers: Vec<i64> = Vec::new();
    let mut seed: i64 = 42;
    for _ in 0..2_000_000 {
        seed = seed * 16807 % 2147483647;
        numbers.push(seed);
    }
    let mut rising = numbers.clone();
    rising.sort_by_key(|number| *number);
    let mut falling = numbers.clone();
    falling.sort_by(|a, b| b.cmp(a));
    let mut sum = 0;
    for index in (0..2_000_000).step_by(1000) {
        sum += rising[index] - falling[index];
    }
    println!("{sum} {} {}", rising[0], falling[0]);
}
