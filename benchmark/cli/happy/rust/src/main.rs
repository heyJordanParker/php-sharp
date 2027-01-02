use std::collections::HashSet;

fn is_happy(number: i64) -> bool {
    let mut seen = HashSet::new();
    let mut left = number;
    while left != 1 && seen.insert(left) {
        let mut sum = 0;
        while left > 0 {
            sum += (left % 10) * (left % 10);
            left /= 10;
        }
        left = sum;
    }
    left == 1
}

fn main() {
    let (mut count, mut sum) = (0, 0);
    for number in 1..12000 {
        if is_happy(number) {
            count += 1;
            sum += number;
        }
    }
    println!("{count} {sum}");
}
