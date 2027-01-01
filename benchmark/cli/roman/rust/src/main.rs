const VALUES: [i64; 13] = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
const SIGNS: [&str; 13] = ["M", "CM", "D", "CD", "C", "XC", "L", "XL", "X", "IX", "V", "IV", "I"];

fn written(number: i64) -> String {
    let mut text = String::new();
    let mut left = number;
    for (value, sign) in VALUES.iter().zip(SIGNS) {
        while left >= *value {
            text.push_str(sign);
            left -= value;
        }
    }
    text
}

fn read(text: &str) -> i64 {
    let (mut sum, mut before) = (0, 0);
    for sign in text.chars() {
        let value = match sign {
            'I' => 1,
            'V' => 5,
            'X' => 10,
            'L' => 50,
            'C' => 100,
            'D' => 500,
            _ => 1000,
        };
        sum += value;
        if value > before && before > 0 {
            sum -= 2 * before;
        }
        before = value;
    }
    sum
}

fn main() {
    let (mut length, mut wrong) = (0, 0);
    for _ in 0..12 {
        for number in 1..4000 {
            let text = written(number);
            length += text.len();
            wrong += i64::from(read(&text) != number);
        }
    }
    println!("{length} {wrong} {}", written(3888));
}
