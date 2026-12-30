fn main() {
    let mut spans = Vec::new();
    let mut x = 13i64;
    for _ in 0..40000 {
        x = x * 48271 % 2147483647;
        let start = x % 1000000;
        spans.push((start, start + x % 23));
    }
    let mut sum = 0;
    for _ in 0..3 {
        let mut sorted = spans.clone();
        sorted.sort_by_key(|span| span.0);
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (start, end) in sorted {
            match merged.last_mut() {
                Some(last) if last.1 >= start => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        sum += merged.len() as i64 + merged.iter().map(|span| span.1 - span.0).sum::<i64>();
        spans = merged.iter().map(|span| (span.0, span.1 + 9)).collect();
    }
    println!("{sum}");
}
