use std::collections::HashMap;

fn escaped(text: &str, escapes: &HashMap<char, &str>) -> String {
    let mut made = String::new();
    for letter in text.chars() {
        match escapes.get(&letter) {
            Some(escape) => made.push_str(escape),
            None => made.push(letter),
        }
    }
    made
}

fn slug(title: &str) -> String {
    let mut made = String::new();
    let mut waits = false;
    for letter in title.to_lowercase().chars() {
        if letter.is_alphanumeric() {
            if waits && !made.is_empty() {
                made.push('-');
            }
            made.push(letter);
            waits = false;
        } else {
            waits = true;
        }
    }
    made
}

fn main() {
    let escapes = HashMap::from([('&', "&amp;"), ('<', "&lt;"), ('>', "&gt;"), ('\'', "&#39;")]);
    let titles = [
        "Ten <b>Great</b> Ways & Means",
        "What's New: The '27 Edition!",
        "  Plain title with nothing special in it  ",
        "a < b && c > d",
    ];
    let mut length = 0;
    let mut last = String::new();
    for turn in 0..5000 {
        let title = format!("{} {}", titles[turn % titles.len()], turn);
        length += escaped(&title, &escapes).chars().count();
        last = slug(&title);
        length += last.chars().count();
    }
    println!("{length} {last}");
}
