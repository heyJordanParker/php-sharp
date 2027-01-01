fn main() {
    let mut line = "X".to_string();
    for _ in 0..8 {
        let mut next = String::new();
        for letter in line.chars() {
            match letter {
                'X' => next.push_str("F+[[X]-X]-F[-FX]+X"),
                'F' => next.push_str("FF"),
                _ => next.push(letter),
            }
        }
        line = next;
    }
    let (mut depth, mut deepest, mut sum, mut at) = (0i64, 0i64, 0i64, 0i64);
    let mut held = Vec::new();
    for letter in line.chars() {
        match letter {
            '[' => {
                held.push(at);
                depth += 1;
                deepest = deepest.max(depth);
            }
            ']' => {
                at = held.pop().unwrap();
                depth -= 1;
            }
            '+' => at += 3,
            '-' => at -= 2,
            _ => sum = (sum + at * depth) % 1000003,
        }
    }
    println!("{} {deepest} {sum}", line.len());
}
