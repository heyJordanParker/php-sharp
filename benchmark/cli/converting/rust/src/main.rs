const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

fn spelled(number: usize) -> String {
    if number < 20 {
        return ONES[number].to_string();
    }
    if number < 100 {
        return if number % 10 == 0 {
            TENS[number / 10].to_string()
        } else {
            format!("{}-{}", TENS[number / 10], ONES[number % 10])
        };
    }
    if number < 1000 {
        let rest = number % 100;
        return if rest == 0 {
            format!("{} hundred", ONES[number / 100])
        } else {
            format!("{} hundred and {}", ONES[number / 100], spelled(rest))
        };
    }
    let rest = number % 1000;
    let first = format!("{} thousand", spelled(number / 1000));
    if rest == 0 { first } else { format!("{first} {}", spelled(rest)) }
}

fn main() {
    let mut sum = 0;
    for number in (1..200000).step_by(13) {
        sum += spelled(number).len();
    }
    println!("{sum} {}", spelled(187342));
}
