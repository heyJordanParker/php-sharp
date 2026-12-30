fn squares(count: i64) -> impl Iterator<Item = i64> {
    (0..count).map(|i| i * i)
}

fn odd(values: impl Iterator<Item = i64>) -> impl Iterator<Item = i64> {
    values.filter(|value| value % 2 == 1)
}

fn main() {
    let mut sum = 0i64;
    for round in 0..20 {
        for value in odd(squares(100_000 + round)) {
            sum = (sum + value) % 1_000_000_007;
        }
        let kept: Vec<i64> =
            squares(50_000).filter(|value| value % 3 == 0).map(|value| value % 1009).collect();
        sum += kept.iter().sum::<i64>();
    }
    println!("{sum}");
}
