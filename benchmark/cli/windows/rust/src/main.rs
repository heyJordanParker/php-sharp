use std::collections::HashSet;

fn main() {
    let mut numbers: Vec<i64> = Vec::new();
    let mut x = 5i64;
    for _ in 0..20000 {
        x = x * 48271 % 2147483647;
        numbers.push(x % 5000);
    }
    let mut sum = 0i64;
    for round in 0..20i64 {
        let moving: Vec<i64> = numbers.windows(5).map(|window| window.iter().sum()).collect();
        sum += moving.iter().max().unwrap();
        let (small, large): (Vec<i64>, Vec<i64>) = numbers.iter().partition(|&&value| value < 2500 + round);
        sum += small.len() as i64 * 3 + large.len() as i64;
        for chunk in numbers.chunks(100) {
            sum += chunk.iter().min().unwrap() + chunk.iter().max().unwrap();
        }
        let pairs: Vec<(i64, i64)> = numbers.iter().copied().zip(moving.iter().copied()).collect();
        for (value, near) in &pairs {
            sum += i64::from(value * 5 > *near);
        }
        let mut seen = HashSet::new();
        let distinct: Vec<i64> = numbers.iter().copied().filter(|value| seen.insert(*value)).collect();
        sum += distinct.len() as i64;
        let flat: Vec<i64> =
            numbers.iter().flat_map(|&value| if value % 100 == 0 { vec![value, round] } else { vec![] }).collect();
        sum += flat.len() as i64;
        sum = numbers.iter().fold(sum, |held, value| (held * 31 + value) % 1000000007);
        sum += numbers.iter().position(|&value| value == 4999 - round).map_or(-1, |at| at as i64);
    }
    println!("{sum}");
}
