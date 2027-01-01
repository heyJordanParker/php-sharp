fn longest(one: &str, other: &str) -> String {
    let (left, right): (Vec<char>, Vec<char>) = (one.chars().collect(), other.chars().collect());
    let width = right.len() + 1;
    let mut lengths = vec![0i64; (left.len() + 1) * width];
    for i in 1..=left.len() {
        for j in 1..width {
            lengths[i * width + j] = if left[i - 1] == right[j - 1] {
                lengths[(i - 1) * width + j - 1] + 1
            } else {
                lengths[(i - 1) * width + j].max(lengths[i * width + j - 1])
            };
        }
    }
    let (mut i, mut j) = (left.len(), right.len());
    let mut found = Vec::new();
    while i > 0 && j > 0 {
        if left[i - 1] == right[j - 1] {
            found.push(left[i - 1]);
            i -= 1;
            j -= 1;
        } else if lengths[(i - 1) * width + j] >= lengths[i * width + j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    found.iter().rev().collect()
}

fn main() {
    let letters: Vec<char> = "abcde".chars().collect();
    let mut x = 37i64;
    let mut sum = 0;
    let mut last = String::new();
    for _ in 0..60 {
        let (mut one, mut other) = (String::new(), String::new());
        for _ in 0..70 {
            x = x * 48271 % 2147483647;
            one.push(letters[(x % 5) as usize]);
            other.push(letters[(x / 5 % 5) as usize]);
        }
        last = longest(&one, &other);
        sum = (sum * 31 + last.len() as i64) % 1000003;
    }
    println!("{sum} {last}");
}
