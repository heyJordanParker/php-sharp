use std::fmt::Write;

fn packed(text: &str) -> String {
    let mut packed = String::new();
    let mut last = ' ';
    let mut count = 0;
    for character in text.chars() {
        if character == last {
            count += 1;
            continue;
        }
        if count > 0 {
            write!(packed, "{count}{last}").unwrap();
        }
        last = character;
        count = 1;
    }
    write!(packed, "{count}{last}").unwrap();
    packed
}

fn plain(packed: &str) -> String {
    let mut plain = String::new();
    let mut count = 0;
    for character in packed.chars() {
        if let Some(digit) = character.to_digit(10) {
            count = count * 10 + digit as usize;
        } else {
            plain.extend(std::iter::repeat_n(character, count));
            count = 0;
        }
    }
    plain
}

fn main() {
    let mut text = String::new();
    let mut x = 21usize;
    for _ in 0..30000 {
        x = x * 48271 % 2147483647;
        text.push_str(&"abcdefgh"[x % 8..x % 8 + 1].repeat(x % 9 + 1));
    }
    let packed = packed(&text);
    let plain = plain(&packed);
    println!("{} {} {} {}", text.len(), packed.len(), plain == text, &packed[..20]);
}
