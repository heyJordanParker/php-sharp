use std::fmt::Write;

fn main() {
    let path = std::env::temp_dir().join(format!("copies-{}", std::process::id()));
    let mut text = String::new();
    for i in 0..100000 {
        writeln!(text, "{i};{};row", i * 7 % 1000).unwrap();
    }
    std::fs::write(&path, &text).unwrap();
    let mut sum = 0i64;
    for _ in 0..5 {
        let held = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<String> = held.lines().map(str::to_string).collect();
        for line in &lines {
            sum += line.split(';').nth(1).unwrap().parse::<i64>().unwrap();
        }
    }
    std::fs::remove_file(&path).unwrap();
    println!("{sum}");
}
