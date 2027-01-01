fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn justified(line: &str, width: usize) -> String {
    let words: Vec<&str> = line.split(' ').collect();
    if words.len() == 1 {
        return line.to_string();
    }
    let letters: usize = words.iter().map(|word| word.chars().count()).sum();
    let gaps = words.len() - 1;
    let spaces = width - letters;
    let mut written = String::new();
    for (index, word) in words.iter().enumerate() {
        written.push_str(word);
        if index < gaps {
            written.push_str(&" ".repeat(spaces / gaps + usize::from(index < spaces % gaps)));
        }
    }
    written
}

fn main() {
    let words = ["a", "sail", "crosses", "the", "évening", "harbour", "while", "lamps", "are", "lit", "slowly"];
    let mut paragraphs = Vec::new();
    let mut seed = 77usize;
    for _ in 0..600 {
        let mut held = Vec::new();
        for _ in 0..120 {
            seed = seed * 16807 % 2147483647;
            held.push(words[seed % 11]);
        }
        paragraphs.push(held.join(" "));
    }
    let text = paragraphs.join("\n");
    let mut pages = Vec::new();
    for (number, paragraph) in text.lines().enumerate() {
        let lines: Vec<String> = wrapped(paragraph, 60).iter().map(|line| justified(line, 60)).collect();
        pages.push(format!("{:>4}. {}", number + 1, lines.join("\n      ")));
    }
    let page = pages.join("\n\n");
    println!("{}", pages[7]);
    let upper = page.to_uppercase();
    let found = upper.find("ÉVENING").map_or(-1, |at| upper[..at].chars().count() as i64);
    println!("{} lines, {} letters, {found}", page.lines().count(), page.chars().count());
}
