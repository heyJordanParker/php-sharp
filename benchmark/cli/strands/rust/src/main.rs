use std::collections::HashMap;
use std::io::Write;

fn main() {
    let letters = ['A', 'C', 'G', 'T'];
    let pairs = HashMap::from([('A', 'T'), ('C', 'G'), ('G', 'C'), ('T', 'A')]);
    let mut strand = String::new();
    let mut x = 42usize;
    for _ in 0..120000 {
        x = (x * 3877 + 29573) % 139968;
        strand.push(letters[x * 4 / 139968]);
    }
    let other: String = strand.chars().rev().map(|letter| pairs.get(&letter).copied().unwrap_or('?')).collect();
    let mut out = std::io::stdout().lock();
    for from in (0..other.len()).step_by(60) {
        writeln!(out, "{}", &other[from..other.len().min(from + 60)]).unwrap();
    }
}
