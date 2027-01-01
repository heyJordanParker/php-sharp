fn grouped(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    let (whole, rest) = text.split_once('.').unwrap();
    let mut made = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            made.push(',');
        }
        made.push(digit);
    }
    made + "." + rest
}

fn main() {
    let mut x = 41i64;
    let lines: Vec<String> = (0..4000)
        .map(|i| {
            x = x * 48271 % 2147483647;
            let price = (x % 100000) as f64 / 100.0;
            let count = x / 100000 % 20;
            let (one, all) = (grouped(price, 2), grouped(price * count as f64, 1));
            format!("{i:05} {one:>10} x {count} = {all} {:X}", x % 255)
        })
        .collect();
    let mut sum = 0;
    for line in &lines {
        sum = (sum * 31 + line.len() as i64) % 1000003;
    }
    println!("{sum} {} {}", lines[17], lines[3999]);
}
