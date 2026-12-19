use std::io::Write;

fn main() {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for i in 0..100_000 {
        writeln!(out, "line {}", i).unwrap();
    }
}
