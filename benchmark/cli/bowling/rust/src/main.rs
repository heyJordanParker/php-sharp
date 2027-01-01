fn scored(rolls: &[i64]) -> i64 {
    let mut sum = 0;
    let mut at = 0;
    for _ in 0..10 {
        if rolls[at] == 10 {
            sum += 10 + rolls[at + 1] + rolls[at + 2];
            at += 1;
        } else if rolls[at] + rolls[at + 1] == 10 {
            sum += 10 + rolls[at + 2];
            at += 2;
        } else {
            sum += rolls[at] + rolls[at + 1];
            at += 2;
        }
    }
    sum
}

fn main() {
    let mut x = 61i64;
    let mut total = 0;
    let mut best = 0;
    for _ in 0..10000 {
        let mut rolls = Vec::new();
        for _ in 0..12 {
            x = x * 48271 % 2147483647;
            let first = x % 11;
            rolls.push(first);
            if first < 10 {
                rolls.push(x / 11 % (11 - first));
            }
        }
        let sum = scored(&rolls);
        best = best.max(sum);
        total = (total + sum) % 1000003;
    }
    println!("{total} {best}");
}
