fn binary(number: i64) -> String {
    if number == 0 {
        return String::from("0");
    }
    let mut digits = String::new();
    let mut left = number;
    while left > 0 {
        digits = format!("{}{digits}", left % 2);
        left /= 2;
    }
    digits
}

fn worth(digits: &str) -> i64 {
    digits.chars().fold(0, |sum, digit| sum * 2 + i64::from(digit.to_digit(10).unwrap()))
}

fn main() {
    let (mut sum, mut length) = (0, 0);
    for number in 0..12000 {
        let digits = binary(number * 37);
        length += digits.chars().count();
        sum = (sum * 7 + worth(&digits)) % 1000003;
    }
    println!("{length} {sum}");
}
