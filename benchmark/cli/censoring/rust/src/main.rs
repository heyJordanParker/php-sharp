fn censored(text: &str, words: &[&str]) -> String {
    let mut made = text.to_string();
    for word in words {
        made = made.replace(word, &"*".repeat(word.len()));
    }
    made
}

fn count_of(text: &str, part: &str) -> usize {
    let mut count = 0;
    let mut rest = text;
    while let Some(at) = rest.find(part) {
        count += 1;
        rest = &rest[at + part.len()..];
    }
    count
}

fn main() {
    let words: Vec<&str> = "secret,hidden,password".split(',').collect();
    let (mut stars, mut length) = (0, 0);
    let mut last = String::new();
    for turn in 0..6000 {
        let text = format!("the secret number {turn} is hidden in a password file, and the secret stays hidden");
        last = censored(&text, &words);
        length += last.chars().count();
        stars += count_of(&last, "**");
    }
    println!("{stars} {length} {last}");
}
