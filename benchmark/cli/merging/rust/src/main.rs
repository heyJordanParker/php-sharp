fn merged(spans: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut sorted = spans.to_vec();
    sorted.sort_by_key(|span| span.0);
    let mut found = Vec::new();
    let (mut low, mut high) = sorted[0];
    for &(start, end) in &sorted {
        if start <= high {
            high = high.max(end);
        } else {
            found.push((low, high));
            (low, high) = (start, end);
        }
    }
    found.push((low, high));
    found
}

fn main() {
    let mut x = 17i64;
    let mut sum = 0;
    for _ in 0..150 {
        let spans: Vec<(i64, i64)> = (0..300)
            .map(|_| {
                x = x * 48271 % 2147483647;
                let start = x % 20000;
                (start, start + x / 20000 % 60)
            })
            .collect();
        let found = merged(&spans);
        sum = (sum * 31 + found.len() as i64 + found.iter().map(|span| span.1 - span.0).sum::<i64>()) % 1000003;
    }
    println!("{sum}");
}
