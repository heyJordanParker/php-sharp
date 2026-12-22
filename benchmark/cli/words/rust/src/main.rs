use std::collections::HashMap;

fn main() {
    let path = std::env::args().nth(1).expect("the words file");
    let text = std::fs::read_to_string(path).expect("the words file is read");
    let mut counts: HashMap<&str, (u64, usize)> = HashMap::new();
    for line in text.lines() {
        for word in line.split(' ') {
            let first = counts.len();
            counts.entry(word).or_insert((0, first)).0 += 1;
        }
    }
    let mut top: Vec<_> = counts.into_iter().collect();
    top.sort_by(|(_, a), (_, b)| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (word, (count, _)) in top.iter().take(10) {
        println!("{word} {count}");
    }
}
