fn main() {
    let lines = ["pen 1.25 12", "paper 4.5 3", "ink 17.95 2", "desk 249.99 1", "lamp 39.9 4"];
    let (mut sum, mut length) = (0.0, 0);
    let mut last = String::new();
    for round in 0..3000i64 {
        let mut total = 0.0;
        for line in lines {
            let parts: Vec<&str> = line.split(' ').collect();
            let price: f64 = parts[1].parse().unwrap();
            let count = parts[2].parse::<i64>().unwrap() + round % 5;
            let cost = price * count as f64;
            total += cost;
            last = format!("{}: {}", parts[0], (cost * 100.0).round() / 100.0);
            length += last.chars().count();
        }
        sum += total * if round % 2 == 0 { 0.9 } else { 1.0 };
    }
    println!("{} {} {}", (sum * 100.0).round() / 100.0, length, last);
}
