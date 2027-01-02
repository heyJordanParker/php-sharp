fn depth(text: &str) -> i64 {
    let (mut depth, mut most) = (0, 0);
    for letter in text.chars() {
        depth += match letter {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        most = most.max(depth);
    }
    most
}

fn nested(count: i64) -> String {
    if count == 0 {
        return String::from("x");
    }
    format!("({}{})", nested(count - 1), if count % 3 == 0 { "()" } else { "" })
}

fn main() {
    let mut sum = 0;
    for turn in 0..3000 {
        let text = nested(turn % 20);
        sum += depth(&text) * text.chars().count() as i64;
    }
    println!("{sum}");
}
