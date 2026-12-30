fn main() {
    let mut numbers = Vec::new();
    let mut names = Vec::new();
    let mut x = 1i64;
    for i in 0..1_000_000 {
        x = x * 16807 % 2147483647;
        numbers.push(x);
        if i % 4 == 0 {
            names.push(format!("name{x}"));
        }
    }
    let mut sorted = numbers.clone();
    sorted.sort();
    let mut by_last = numbers.clone();
    by_last.sort_by_key(|number| number % 1000);
    names.sort();
    println!("{} {} {}", sorted[0], sorted[500000], sorted[999999]);
    println!("{} {} {}", by_last[0], by_last[500000], by_last[999999]);
    println!("{} {} {}", names[0], names[125000], names[249999]);
}
