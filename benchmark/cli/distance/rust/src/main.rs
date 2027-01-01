fn distance(one: &[char], other: &[char]) -> i64 {
    let mut before: Vec<i64> = (0..=other.len() as i64).collect();
    for row in 1..=one.len() {
        let mut now: Vec<i64> = vec![row as i64];
        for column in 1..=other.len() {
            let change = before[column - 1] + i64::from(one[row - 1] != other[column - 1]);
            let mut least = before[column] + 1;
            if now[column - 1] + 1 < least {
                least = now[column - 1] + 1;
            }
            now.push(if change < least { change } else { least });
        }
        before = now;
    }
    before[other.len()]
}

fn main() {
    let mut words: Vec<String> = Vec::new();
    let mut seed: u32 = 3;
    for _ in 0..300 {
        let mut word = String::new();
        for _ in 0..12 {
            seed = (u64::from(seed) * 16807 % 2147483647) as u32;
            word.push(char::from_u32(97 + seed % 5).unwrap());
        }
        words.push(word);
    }
    let mut total = 0;
    for one in &words {
        for other in &words {
            let (one, other): (Vec<char>, Vec<char>) = (one.chars().collect(), other.chars().collect());
            total += distance(&one, &other);
        }
    }
    println!("{total}");
}
