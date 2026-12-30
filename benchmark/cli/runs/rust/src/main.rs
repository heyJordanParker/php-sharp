use std::fmt::Write;

fn pack(text: &str) -> String {
    let mut packed = String::new();
    let (mut last, mut count) = (' ', 0);
    for letter in text.chars() {
        if count > 0 && letter == last {
            count += 1;
            continue;
        }
        if count > 0 {
            write!(packed, "{count}{last}").expect("a string takes it");
        }
        last = letter;
        count = 1;
    }
    write!(packed, "{count}{last}").expect("a string takes it");
    packed
}

fn unpack(packed: &str) -> String {
    let mut text = String::new();
    let mut count = 0;
    for letter in packed.chars() {
        if let Some(digit) = letter.to_digit(10) {
            count = count * 10 + digit as usize;
        } else {
            text.extend(std::iter::repeat_n(letter, count));
            count = 0;
        }
    }
    text
}

fn main() {
    let mut text = String::new();
    let mut x = 3i64;
    for _ in 0..20000 {
        x = x * 48271 % 2147483647;
        text.push_str(&((97 + (x % 5) as u8) as char).to_string().repeat((x % 7 + 1) as usize));
    }
    let mut sum = 0;
    for _ in 0..10 {
        let packed = pack(&text);
        let back = unpack(&packed);
        sum += packed.len() + back.len() + usize::from(back == text);
    }
    println!("{sum}");
}
