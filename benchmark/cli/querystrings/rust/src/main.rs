fn built(parts: &[(String, String)]) -> String {
    let pairs: Vec<String> = parts.iter().map(|(key, value)| format!("{key}={}", value.replace(' ', "+"))).collect();
    pairs.join("&")
}

fn parsed(text: &str) -> Vec<(String, String)> {
    let mut parts: Vec<(String, String)> = Vec::new();
    for pair in text.split('&') {
        let halves: Vec<&str> = pair.split('=').collect();
        let value = if halves.len() > 1 { halves[1].replace('+', " ") } else { String::new() };
        match parts.iter_mut().find(|(key, _)| key == halves[0]) {
            Some(part) => part.1 = value,
            None => parts.push((halves[0].to_string(), value)),
        }
    }
    parts
}

fn main() {
    let (mut length, mut same) = (0, 0);
    for at in 0..4000 {
        let query =
            format!("page={}&sort=name+of+item&filter=red+{}&empty&size={}", at % 50, at % 7, at % 3 * 25);
        let built = built(&parsed(&query));
        length += built.chars().count();
        if built.replace("empty=", "empty") == query {
            same += 1;
        }
    }
    println!("{length} {same}");
}
