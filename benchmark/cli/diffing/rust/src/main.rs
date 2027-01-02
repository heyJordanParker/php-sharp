fn lines(old: &[String], fresh: &[String]) -> Vec<String> {
    let width = fresh.len() + 1;
    let mut lengths = vec![0i64; (old.len() + 1) * width];
    for left in (0..old.len()).rev() {
        for right in (0..fresh.len()).rev() {
            lengths[left * width + right] = if old[left] == fresh[right] {
                lengths[(left + 1) * width + right + 1] + 1
            } else {
                lengths[(left + 1) * width + right].max(lengths[left * width + right + 1])
            };
        }
    }
    let mut made = Vec::new();
    let (mut left, mut right) = (0, 0);
    while left < old.len() && right < fresh.len() {
        if old[left] == fresh[right] {
            made.push(format!(" {}", old[left]));
            left += 1;
            right += 1;
        } else if lengths[(left + 1) * width + right] >= lengths[left * width + right + 1] {
            made.push(format!("-{}", old[left]));
            left += 1;
        } else {
            made.push(format!("+{}", fresh[right]));
            right += 1;
        }
    }
    made.extend(old[left..].iter().map(|line| format!("-{line}")));
    made.extend(fresh[right..].iter().map(|line| format!("+{line}")));
    made
}

fn main() {
    let mut sum = 0;
    for round in 0..12 {
        let (mut old, mut fresh) = (Vec::new(), Vec::new());
        for at in 0..130 {
            old.push(format!("line {} of the file", at * 7 % 50));
            if at % (round + 3) != 0 {
                fresh.push(format!("line {} of the file", at * 7 % 50));
            }
            if at % 11 == round {
                fresh.push(format!("added {at}"));
            }
        }
        let made = lines(&old, &fresh);
        sum += made.iter().filter(|line| line.starts_with('+')).count() * 1000
            + made.iter().filter(|line| line.starts_with('-')).count();
    }
    println!("{sum}");
}
