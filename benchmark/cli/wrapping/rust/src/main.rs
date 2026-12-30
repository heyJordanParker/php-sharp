fn main() {
    let words = ["the", "committee", "of", "a", "small", "town", "discussed", "bridges", "and", "its", "river"];
    let mut text = String::new();
    let mut x = 3usize;
    for _ in 0..40000 {
        x = x * 48271 % 2147483647;
        text.push_str(words[x % words.len()]);
        text.push(' ');
    }
    let mut sum = 0usize;
    for width in [30, 50, 72, 100] {
        let mut line = String::new();
        let mut lines: Vec<String> = Vec::new();
        for word in text.split(' ') {
            if line.len() + word.len() + 1 > width {
                lines.push(line.trim().to_owned());
                line.clear();
            }
            line.push_str(word);
            line.push(' ');
        }
        lines.push(line.trim().to_owned());
        let page = lines.iter().map(|held| format!("{held:<width$}")).collect::<Vec<_>>().join("|\n");
        sum = (sum * 31 + page.len() + lines.len()) % 1000000007;
    }
    println!("{sum}");
}
