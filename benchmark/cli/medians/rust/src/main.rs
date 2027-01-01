fn main() {
    let width = 501;
    let mut x = 21i64;
    let values: Vec<i64> = (0..60000)
        .map(|_| {
            x = x * 48271 % 2147483647;
            x % 10000
        })
        .collect();
    let mut sorted: Vec<i64> = Vec::new();
    let mut sum = 0;
    for (i, value) in values.iter().enumerate() {
        sorted.insert(sorted.partition_point(|held| held < value), *value);
        if sorted.len() > width {
            let gone = values[i - width];
            sorted.remove(sorted.partition_point(|held| *held < gone));
        }
        sum += sorted[sorted.len() / 2];
    }
    println!("{sum} {}", sorted.len());
}
