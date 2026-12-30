use std::collections::HashMap;

fn main() {
    let escapes = HashMap::from([('"', "\\\""), ('\\', "\\\\"), ('\n', "\\n"), ('\t', "\\t")]);
    let mut text = String::new();
    for i in 0..2000 {
        text.push_str(&format!("The {i}th line has \"quoted\" words\tand a \\ slash.\n"));
    }
    let mut sum = 0;
    for _ in 0..10 {
        let mut out = String::from("\"");
        for character in text.chars() {
            match escapes.get(&character) {
                Some(escape) => out.push_str(escape),
                None => out.push(character),
            }
        }
        out.push('"');
        let turned = text.split(' ').rev().collect::<Vec<_>>().join(" ");
        sum += out.len() + turned.len() + turned.find("slash").unwrap_or(0);
    }
    println!("{sum}");
}
