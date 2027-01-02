fn hex(part: i64) -> String {
    format!("{part:02x}")
}

fn value(letter: &str) -> i64 {
    "0123456789abcdef".find(letter).unwrap_or(0) as i64
}

fn channel(colour: &str, at: usize) -> i64 {
    value(&colour[at..at + 1]) * 16 + value(&colour[at + 1..at + 2])
}

fn mixed(one: &str, two: &str) -> String {
    let mut made = String::from("#");
    for at in [1, 3, 5] {
        made += &hex((channel(one, at) + channel(two, at)) / 2);
    }
    made
}

fn main() {
    let mut colour = String::from("#336699");
    let mut sum = 0;
    for turn in 0..8000 {
        let other = format!("#{}{}{}", hex(turn * 7 % 256), hex(turn * 13 % 256), hex(turn * 29 % 256));
        colour = mixed(&colour, &other);
        sum = (sum * 3 + channel(&colour, 3)) % 1000003;
    }
    println!("{colour} {sum}");
}
