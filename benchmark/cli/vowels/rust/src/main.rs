fn shifted(word: &str) -> String {
    if word.starts_with(|first| "aeiou".contains(first)) {
        return format!("{word}way");
    }
    let mut at = 1;
    while at < word.len() && !"aeiouy".contains(&word[at..at + 1]) {
        at += 1;
    }
    format!("{}{}ay", &word[at..], &word[..at])
}

fn main() {
    let mut length = 0;
    let mut last = String::new();
    for turn in 0..1500 {
        let text = format!("the strong quick runner {turn} eats every small apple by the shiny window");
        last = text.split(' ').map(shifted).collect::<Vec<_>>().join(" ");
        length += last.chars().count();
    }
    println!("{length} {last}");
}
