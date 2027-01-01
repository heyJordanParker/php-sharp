use std::collections::HashSet;

fn readings(count: usize) -> impl Iterator<Item = i64> {
    let mut seed = 30i64;
    (0..count).map(move |_| {
        seed = seed * 16807 % 2147483647;
        seed % 200
    })
}

fn main() {
    let warm: Vec<i64> =
        readings(200000).filter(|value| value % 7 != 0).map(|value| value * 9 / 5 + 32).take(150000).collect();
    println!("{} {}", warm.len(), warm.iter().sum::<i64>());
    let means: Vec<i64> = warm.windows(8).map(|window| window.iter().sum::<i64>() / 8).collect();
    println!("{} {}", means.iter().max().unwrap(), means.iter().min().unwrap());
    let (high, low): (Vec<i64>, Vec<i64>) = warm.iter().partition(|value| **value > 200);
    println!("{} {}", high.len(), low.len());
    let pairs: Vec<i64> = high.iter().zip(&low).map(|(one, other)| one - other).collect();
    println!("{} {}", pairs.len(), pairs.iter().fold(0, |sum, one| (sum * 7 + one) % 10007));
    let chunks: Vec<i64> = warm
        .chunks(100)
        .map(|chunk| {
            let mut sorted = chunk.to_vec();
            sorted.sort();
            sorted[50]
        })
        .collect();
    let mut distinct = chunks.clone();
    distinct.sort();
    distinct.dedup();
    println!("{} {} {}", chunks.len(), distinct.len(), chunks.iter().collect::<HashSet<_>>().len());
    println!("{} {}", warm.iter().any(|value| *value == 33), warm.iter().all(|value| *value < 400));
}
