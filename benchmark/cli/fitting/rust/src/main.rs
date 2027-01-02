use std::collections::HashMap;

fn fits(sizes: &[i64], room: i64, known: &HashMap<String, i64>, at: usize) -> i64 {
    if at == sizes.len() || room == 0 {
        return if room == 0 { 1 } else { 0 };
    }
    if let Some(before) = known.get(&format!("{at}/{room}")) {
        return *before;
    }
    fits(sizes, room, known, at + 1)
        + if room >= sizes[at] { fits(sizes, room - sizes[at], known, at + 1) } else { 0 }
}

fn main() {
    let mut sum = 0;
    for round in 0..12 {
        let sizes: Vec<i64> = (0..14).map(|at| (at * 7 + round) % 23 + 2).collect();
        sum += fits(&sizes, 60 + round, &HashMap::new(), 0);
    }
    println!("{sum}");
}
