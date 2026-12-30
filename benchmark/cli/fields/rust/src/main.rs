use std::fmt::Write;

fn cells(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => found.push(std::mem::take(&mut cell)),
            _ => cell.push(letter),
        }
    }
    found.push(cell);
    found
}

fn main() {
    let mut text = String::new();
    for i in 0..20000 {
        let note = if i % 7 == 0 { "" } else { "note" };
        writeln!(text, "\"item {i}\",{},\"said \"\"yes\"\" {}\",{note}", i * 3, i % 5).unwrap();
    }
    let (mut sum, mut quoted) = (0usize, 0);
    for line in text.lines() {
        let cells = cells(line);
        sum = (sum + cells[1].parse::<usize>().unwrap() + cells[0].chars().count()) % 1_000_000_007;
        quoted += usize::from(cells[2].contains('"'));
        sum += cells.len() + cells[3].chars().count();
    }
    println!("{sum} {quoted}");
}
