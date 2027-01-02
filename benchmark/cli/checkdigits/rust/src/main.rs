fn is_valid(number: &str) -> bool {
    let (mut sum, mut is_second) = (0, false);
    for letter in number.chars().rev() {
        let Some(mut digit) = letter.to_digit(10) else {
            continue;
        };
        if is_second {
            digit *= 2;
            if digit > 9 {
                digit -= 9;
            }
        }
        sum += digit;
        is_second = !is_second;
    }
    sum % 10 == 0
}

fn grouped(number: i64) -> String {
    let digits = format!("{number:016}");
    let mut made = String::new();
    for at in (0..16).step_by(4) {
        if at > 0 {
            made.push(' ');
        }
        made.push_str(&digits[at..at + 4]);
    }
    made
}

fn main() {
    let (mut valid, mut x) = (0, 31i64);
    let mut last = String::new();
    for _ in 0..12000 {
        x = x * 48271 % 2147483647;
        let number = grouped(x * 7919);
        if is_valid(&number) {
            valid += 1;
            last = number;
        }
    }
    println!("{valid} {last}");
}
