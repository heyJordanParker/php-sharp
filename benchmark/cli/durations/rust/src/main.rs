fn part(count: i64, name: &str) -> String {
    if count == 1 { format!("1 {name}") } else { format!("{count} {name}s") }
}

fn shown(seconds: i64) -> String {
    if seconds == 0 {
        return String::from("now");
    }
    let parts: Vec<String> = [
        (seconds / 86400, "day"),
        (seconds % 86400 / 3600, "hour"),
        (seconds % 3600 / 60, "minute"),
        (seconds % 60, "second"),
    ]
    .iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, name)| part(*count, name))
    .collect();
    match parts.as_slice() {
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {}", first.join(", "), last),
        [] => String::new(),
    }
}

fn main() {
    let (mut x, mut length) = (77i64, 0);
    let mut last = String::new();
    for turn in 0..20000 {
        x = x * 48271 % 2147483647;
        last = shown(x % if turn % 5 == 0 { 100 } else { 400000 });
        length += last.chars().count();
    }
    println!("{length} {last}");
}
