fn filled(line: &[&str], spaces: usize) -> String {
    if line.len() == 1 {
        return format!("{}{}", line[0], " ".repeat(spaces));
    }
    let gaps = line.len() - 1;
    let mut text = line[0].to_string();
    for i in 1..line.len() {
        text.push_str(&" ".repeat(spaces / gaps + usize::from(i <= spaces % gaps)));
        text.push_str(line[i]);
    }
    text
}

fn main() {
    let words =
        ["the", "quick", "brown", "fox", "jumps", "over", "a", "lazy", "dog", "while", "seven", "sphinxes", "judge"];
    let mut x = 41i64;
    let text: Vec<&str> = (0..4000)
        .map(|_| {
            x = x * 48271 % 2147483647;
            words[(x % 13) as usize]
        })
        .collect();
    let mut sum = 0;
    let mut last = String::new();
    for width in 30..50 {
        let mut line: Vec<&str> = Vec::new();
        let (mut length, mut count) = (0, 0);
        for word in &text {
            if length + line.len() + word.len() > width {
                last = filled(&line, width - length);
                sum += last.len();
                count += 1;
                line.clear();
                length = 0;
            }
            line.push(word);
            length += word.len();
        }
        sum += count;
    }
    println!("{sum} {last}");
}
