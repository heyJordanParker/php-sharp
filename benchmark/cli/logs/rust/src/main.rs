use std::collections::HashSet;

fn main() {
    let lines: Vec<String> = (0..100_000i64)
        .map(|i| {
            let level = if i % 10 == 0 {
                "ERROR"
            } else if i % 3 == 0 {
                "WARN"
            } else {
                "INFO"
            };

            format!("  2026-12-{} [{level}] user={} path=/api/items/{} took={}ms  ", i % 28 + 1, i % 500, i % 77, i % 900)
        })
        .collect();
    let (mut errors, mut slow, mut length) = (0, 0, 0);
    let mut paths: HashSet<String> = HashSet::new();
    for line in &lines {
        let text = line.trim();
        if text.contains("[ERROR]") {
            errors += 1;
        }
        let from = text.find("path=").unwrap_or(0);
        let until = text[from..].find(' ').map_or(text.len(), |at| from + at);
        let path = &text[from + 5..until];
        if path.starts_with("/api/") && !path.ends_with("/7") {
            paths.insert(path.trim_start_matches("/api/").to_owned());
        }
        if text.ends_with("99ms") {
            slow += 1;
        }
        length += text.replace("user=", "u:").chars().count();
    }
    println!("{errors} {slow} {length} {}", paths.len());
}
