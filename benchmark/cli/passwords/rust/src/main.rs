fn score(password: &str) -> i64 {
    let (mut digits, mut uppers, mut lowers, mut others, mut repeats) = (0, 0, 0, 0, 0);
    let mut last = None;
    for letter in password.chars() {
        if letter.is_ascii_digit() {
            digits += 1;
        } else if letter.is_ascii_lowercase() {
            lowers += 1;
        } else if letter.is_ascii_uppercase() {
            uppers += 1;
        } else {
            others += 1;
        }
        if Some(letter) == last {
            repeats += 1;
        }
        last = Some(letter);
    }
    let mut score = password.chars().count() as i64;
    score += if digits > 0 { 2 } else { 0 };
    score += if uppers > 0 { 2 } else { 0 };
    score += if lowers > 0 { 2 } else { 0 };
    score += if others > 0 { 3 } else { 0 };
    score - repeats
}

fn main() {
    let letters: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!?-_".chars().collect();
    let (mut x, mut strong, mut sum) = (5i64, 0, 0);
    let mut best = String::new();
    for _ in 0..15000 {
        let mut password = String::new();
        x = x * 48271 % 2147483647;
        let length = x % 12 + 4;
        for _ in 0..length {
            x = x * 48271 % 2147483647;
            password.push(letters[x as usize % letters.len()]);
        }
        let worth = score(&password);
        sum += worth;
        if worth >= 20 {
            strong += 1;
        }
        if best.is_empty() || worth > score(&best) {
            best = password;
        }
    }
    println!("{} {} {}", strong, sum, best);
}
