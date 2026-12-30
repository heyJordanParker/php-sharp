use std::fmt::Write;

fn main() {
    let mut text = String::new();
    for i in 0..4000 {
        write!(text, "item {{name{}}} costs {{price{}}} each, ", i % 50, i % 9).unwrap();
    }
    let mut sum = 0;
    for _ in 0..10 {
        let mut at = 0;
        let mut filled = String::new();
        while let Some(open) = text[at..].find('{').map(|open| open + at) {
            let close = text[open..].find('}').map_or(text.len(), |close| close + open);
            let name = &text[open + 1..close];
            filled.push_str(&text[at..open]);
            if name.starts_with("price") {
                write!(filled, "${}.50", &name[5..]).unwrap();
            } else {
                filled.push_str(&name.to_uppercase());
            }
            at = close + 1;
        }
        filled.push_str(&text[at..]);
        sum += filled.len() + filled.rfind("NAME7").unwrap_or(0);
    }
    println!("{sum}");
}
