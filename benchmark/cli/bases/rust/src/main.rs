const DIGITS: &str = "0123456789abcdefghijklmnopqrstuvwxyz";

fn written(value: i64, base: i64) -> String {
    if value == 0 {
        return "0".to_string();
    }
    let mut left = value;
    let mut text = Vec::new();
    while left > 0 {
        text.push(DIGITS.as_bytes()[(left % base) as usize]);
        left /= base;
    }
    text.reverse();
    String::from_utf8(text).unwrap()
}

fn read(text: &str, base: i64) -> i64 {
    text.chars().fold(0, |value, letter| value * base + DIGITS.find(letter).unwrap_or(0) as i64)
}

fn main() {
    let mut x = 37i64;
    let (mut length, mut wrong) = (0, 0);
    for i in 0..40000 {
        x = x * 48271 % 2147483647;
        let base = i % 35 + 2;
        let text = written(x, base);
        length += text.len();
        wrong += i64::from(read(&text, base) != x);
    }
    println!("{length} {wrong} {}", written(x, 36));
}
