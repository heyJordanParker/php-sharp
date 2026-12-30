fn permuted(left: &str) -> Vec<String> {
    if left.len() == 1 {
        return vec![left.to_owned()];
    }
    let mut found = Vec::new();
    for at in 0..left.len() {
        let first = &left[at..at + 1];
        let rest = format!("{}{}", &left[..at], &left[at + 1..]);
        for word in permuted(&rest) {
            found.push(format!("{first}{word}"));
        }
    }
    found
}

fn is_mirrored(word: &str) -> bool {
    let letters: Vec<char> = word.chars().collect();
    (0..letters.len() / 2).all(|at| letters[at] == letters[letters.len() - 1 - at])
}

fn main() {
    let mut sum = 0;
    for word in permuted("abcdefg") {
        let other: String = word.chars().rev().collect();
        sum += i64::from(is_mirrored(&(word.clone() + &other)));
        sum += if word.starts_with("gf") { 10 } else { 0 };
    }
    println!("{sum}");
}
