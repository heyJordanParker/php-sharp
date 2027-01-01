fn main() {
    let mut counts = vec![0i64; 20];
    let mut x = 71i64;
    let mut sum = 0;
    let mut last = String::new();
    for _ in 0..300 {
        for _ in 0..200 {
            x = x * 48271 % 2147483647;
            counts[((x % 20 + x / 20 % 20) / 2) as usize] += 1;
        }
        let most = *counts.iter().max().unwrap();
        let lines: Vec<String> = counts
            .iter()
            .enumerate()
            .map(|(i, count)| format!("{i:>2} |{:<40}| {count}", "#".repeat((count * 40 / most) as usize)))
            .collect();
        let text = lines.join("\n");
        sum = (sum * 31 + text.len() as i64) % 1000003;
        last = lines[9].clone();
    }
    println!("{sum} {last}");
}
