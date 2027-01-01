fn main() {
    let mut text = String::new();
    let mut x = 9i64;
    for _ in 0..1500 {
        x = x * 48271 % 2147483647;
        text.push_str(["ba", "na", "an", "s", "ban"][(x % 5) as usize]);
    }
    let mut sorted: Vec<usize> = (0..text.len()).collect();
    sorted.sort_by(|a, b| text[*a..].cmp(&text[*b..]));
    let bytes = text.as_bytes();
    let (mut longest, mut best) = (0, 0);
    for pair in sorted.windows(2) {
        let (one, two) = (pair[0], pair[1]);
        let mut same = 0;
        while one + same < bytes.len() && two + same < bytes.len() && bytes[one + same] == bytes[two + same] {
            same += 1;
        }
        if same > longest {
            longest = same;
            best = one;
        }
    }
    println!("{} {} {}", sorted.len(), longest, &text[best..best + longest]);
}
