fn grouped(digits: &str) -> String {
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn main() {
    let mut bytes = 0;
    let mut last = String::new();
    for i in 0..100_000i64 {
        let amount = (i * 7919 % 1_000_000) as f64 / 100.0;
        let name = format!("item {}", i % 977);
        let written = format!("{amount:.2}");
        let (whole, cents) = written.split_once('.').unwrap();
        let money = format!("{}.{cents}", grouped(whole));
        last = format!("{name:<12}{money:>12} {} {}", grouped(&(i * 31).to_string()), name.to_uppercase());
        bytes += last.chars().count();
    }
    println!("{bytes} {last}");
}
