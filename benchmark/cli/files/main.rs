fn main() {
    let path = std::env::args().nth(1).expect("the file's path");
    let lines: Vec<String> = (0..200_000).map(|i| format!("line {}", i)).collect();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    let read = std::fs::read_to_string(&path).unwrap();
    let mut count: i64 = 0;
    let mut length: i64 = 0;
    for line in read.lines() {
        count += 1;
        length += line.len() as i64;
    }
    std::fs::remove_file(&path).unwrap();
    println!("{} {}", count, length);
}
