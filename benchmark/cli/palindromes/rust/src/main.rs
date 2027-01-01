fn reach(letters: &[char], left: i64, right: i64) -> i64 {
    let (mut low, mut high) = (left, right);
    while low >= 0 && high < letters.len() as i64 && letters[low as usize] == letters[high as usize] {
        low -= 1;
        high += 1;
    }
    high - low - 1
}

fn longest(text: &str) -> String {
    let letters: Vec<char> = text.chars().collect();
    let (mut start, mut length) = (0, 0);
    for i in 0..letters.len() as i64 {
        let best = reach(&letters, i, i).max(reach(&letters, i, i + 1));
        if best > length {
            length = best;
            start = i - (best - 1) / 2;
        }
    }
    text[start as usize..(start + length) as usize].to_string()
}

fn main() {
    let parts = ["ab", "ba", "a", "aa", "b"];
    let mut x = 41i64;
    let mut sum = 0;
    let mut last = String::new();
    for _ in 0..400 {
        let mut text = Vec::new();
        for _ in 0..200 {
            x = x * 48271 % 2147483647;
            text.push(parts[(x % 5) as usize]);
        }
        last = longest(&text.join(""));
        sum += last.len();
    }
    println!("{sum} {last}");
}
