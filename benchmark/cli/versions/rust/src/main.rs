use std::cmp::Ordering;

fn parts(version: &str) -> Vec<i64> {
    version.split('.').map(|part| part.parse().unwrap()).collect()
}

fn order(one: &[i64], other: &[i64]) -> Ordering {
    one.cmp(other)
}

fn main() {
    let mut x = 43i64;
    let versions: Vec<String> = (0..1500)
        .map(|_| {
            x = x * 48271 % 2147483647;
            if x % 4 == 0 {
                format!("{}.{}", x % 7, x / 7 % 12)
            } else {
                format!("{}.{}.{}", x % 7, x / 7 % 12, x / 84 % 30)
            }
        })
        .collect();
    let mut sum = 0;
    for turn in 0..4 {
        let mut sorted: Vec<&String> = versions.iter().collect();
        sorted.sort_by(|a, b| order(&parts(a), &parts(b)));
        sum = sum * 31 % 1000003 + sorted[700].len() + sorted[turn].len();
        if turn == 3 {
            println!("{sum} {} {}", sorted[0], sorted[1499]);
        }
    }
}
