fn main() {
    let (mut values, mut rows) = (Vec::new(), Vec::new());
    let mut x = 71i64;
    for i in 0..4000 {
        x = x * 48271 % 2147483647;
        values.push(x % 2000);
        if i % 4 == 0 {
            rows.push(vec![x % 50, x % 7, x % 11]);
        }
    }
    let mut sum = 0;
    for by in 1..=50i64 {
        sum += values.iter().map(|value| value * by + 1).filter(|value| value % 3 == 0).count() as i64;
        sum += values.iter().filter(|value| *value / by % 2 == 0).map(|value| value * value).map(|value| value % 1000).sum::<i64>();
        sum += rows.iter().filter(|row| row[1] + row[2] > by % 13).count() as i64;
        sum += rows.iter().map(|row| row[0] * 3 + row[1]).filter(|one| *one > by).sum::<i64>();
    }
    println!("{sum}");
}
