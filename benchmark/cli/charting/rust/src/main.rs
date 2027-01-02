fn chart(values: &[usize], width: usize) -> String {
    let most = values.iter().copied().max().unwrap_or(1).max(1);
    let mut chart = String::new();
    for (at, value) in values.iter().enumerate() {
        let filled = value * width / most;
        chart += &format!("{at:>3} {}{} {value}\n", "#".repeat(filled), ".".repeat(width - filled));
    }
    chart
}

fn main() {
    let (mut x, mut length) = (29usize, 0);
    let mut last = String::new();
    for _ in 0..700 {
        let mut values = Vec::new();
        for _ in 0..12 {
            x = x * 48271 % 2147483647;
            values.push(x % 1000);
        }
        last = chart(&values, 40);
        length += last.chars().count();
    }
    println!("{length}");
    println!("{last}");
}
