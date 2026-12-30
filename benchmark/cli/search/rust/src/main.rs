use std::fmt::Write;

fn main() {
    let mut text = String::new();
    for i in 0..40000 {
        if i % 100 == 0 {
            text.push_str("a needle in here, ");
        } else {
            write!(text, "straw {}, ", i % 1000).unwrap();
        }
    }
    let mut found = 0;
    let mut at = text.find("needle");
    while let Some(place) = at {
        found += 1;
        at = text[place + 1..].find("needle").map(|next| place + 1 + next);
    }
    let changed = text.replace("straw", "hay").replace(", ", ";");
    let mut long = 0;
    for part in changed.split(';') {
        long += usize::from(part.starts_with("hay 9"));
        long += usize::from(part.ends_with("99"));
    }
    println!("{found} {} {long} {}", changed.chars().count(), text.contains("no such thing"));
}
