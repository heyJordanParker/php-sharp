use std::collections::HashMap;

fn main() {
    let letters = [b'A', b'C', b'G', b'T'];
    let mut sequence = Vec::new();
    let mut x = 42usize;
    for _ in 0..100000 {
        x = (x * 3877 + 29573) % 139968;
        sequence.push(letters[x * 4 / 139968]);
    }
    for size in [1, 2, 4, 8] {
        let mut counts: HashMap<&[u8], i64> = HashMap::new();
        for frame in sequence.windows(size) {
            *counts.entry(frame).or_insert(0) += 1;
        }
        let mut names: Vec<_> = counts.iter().collect();
        names.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        println!("{size} {} {} {}", counts.len(), String::from_utf8_lossy(names[0].0), names[0].1);
    }
}
