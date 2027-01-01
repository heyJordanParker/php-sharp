use std::collections::BTreeMap;

fn factors(number: i64) -> BTreeMap<i64, i64> {
    let mut found = BTreeMap::new();
    let mut left = number;
    let mut by = 2;
    while by * by <= left {
        while left % by == 0 {
            *found.entry(by).or_insert(0) += 1;
            left /= by;
        }
        by += 1;
    }
    if left > 1 {
        *found.entry(left).or_insert(0) += 1;
    }
    found
}

fn main() {
    let mut sum = 0;
    for number in 2..12000 {
        let mut divisors = 1;
        for (prime, times) in factors(number) {
            divisors *= times + 1;
            sum = (sum + prime) % 1000003;
        }
        sum = (sum * 3 + divisors) % 1000003;
    }
    println!("{sum}");
}
