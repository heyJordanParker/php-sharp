fn words(seed: i64, count: usize) -> Vec<String> {
    let mut x = seed;
    (0..count)
        .map(|_| {
            x = x * 48271 % 2147483647;
            ["return sum;", "}", "", "let i = 0;", "sum += i;", "if (sum > 9) {"][(x % 6) as usize].to_string()
        })
        .collect()
}

fn main() {
    let before = words(3, 900);
    let after: Vec<String> = words(3, 400).into_iter().chain(words(8, 520)).collect();
    let mut longest = vec![vec![0i64; after.len() + 1]; before.len() + 1];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            longest[i][j] = if before[i] == after[j] {
                longest[i + 1][j + 1] + 1
            } else {
                longest[i + 1][j].max(longest[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut lines = Vec::new();
    while i < before.len() && j < after.len() {
        if before[i] == after[j] {
            lines.push(format!("  {}", before[i]));
            i += 1;
            j += 1;
        } else if longest[i + 1][j] >= longest[i][j + 1] {
            lines.push(format!("- {}", before[i]));
            i += 1;
        } else {
            lines.push(format!("+ {}", after[j]));
            j += 1;
        }
    }
    println!("{} {} {}", longest[0][0], lines.len(), lines.join("|").len());
}
