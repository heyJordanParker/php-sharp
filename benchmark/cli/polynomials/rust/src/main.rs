fn times(one: &[i64], two: &[i64]) -> Vec<i64> {
    let mut made = vec![0; one.len() + two.len() - 1];
    for (left, a) in one.iter().enumerate() {
        for (right, b) in two.iter().enumerate() {
            made[left + right] = (made[left + right] + a * b) % 10007;
        }
    }
    made
}

fn at(polynomial: &[i64], x: i64) -> i64 {
    polynomial.iter().rev().fold(0, |sum, factor| (sum * x + factor) % 10007)
}

fn shown(polynomial: &[i64]) -> String {
    let parts: Vec<String> = polynomial
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, factor)| **factor != 0)
        .map(|(power, factor)| if power == 0 { format!("{factor}") } else { format!("{factor}x^{power}") })
        .collect();
    parts.join(" + ")
}

fn main() {
    let mut sum = 0i64;
    let mut last = String::new();
    for round in 1..400 {
        let mut power = vec![1];
        for _ in 0..12 {
            power = times(&power, &[round % 7 + 1, 1, round % 5]);
        }
        sum = (sum + at(&power, round)) % 1000003;
        last = shown(&power);
        sum += last.len() as i64;
    }
    println!("{sum} {last}");
}
