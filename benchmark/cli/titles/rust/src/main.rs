fn title(text: &str) -> String {
    let mut starts = true;
    let mut title = String::with_capacity(text.len());
    for letter in text.chars() {
        if starts { title.extend(letter.to_uppercase()) } else { title.push(letter) }
        starts = letter == ' ';
    }
    title
}

fn main() {
    let mut sum = 0;
    let mut last = String::new();
    for i in 0..30000 {
        let raw = format!("  --the quick brown fox {i} jumps, over the LAZY dog!  ");
        let plain = raw.trim_start().trim_end().trim_start_matches('-');
        let title = title(plain);
        let name = title.strip_suffix('!').unwrap_or(&title);
        let name = format!("{}{}", name[..1].to_lowercase(), &name[1..]);
        let mut letters = 0;
        for character in name.chars() {
            letters += if character.is_alphanumeric() { 1 } else if character.is_whitespace() { 2 } else { 0 };
        }
        last = format!("{:*<64}", format!("{:.>60}", name.to_uppercase()));
        sum += letters + last.len() + usize::from(name.to_lowercase() == plain.to_lowercase());
    }
    println!("{sum} {last}");
}
