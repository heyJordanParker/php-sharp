fn line(number: i64) -> String {
    format!("{number},item-{},{}", number % 1000, number * 7 % 9973)
}

fn main() {
    let mut lines = Vec::new();
    for number in 0..500_000 {
        lines.push(line(number));
    }
    let file = lines.join("\n");
    let mut total = 0;
    let mut longest = String::new();
    for line in file.split('\n') {
        let fields: Vec<&str> = line.split(',').collect();
        total += fields[2].parse::<i64>().expect("a number");
        if fields[1].len() > longest.len() {
            longest = fields[1].to_uppercase();
        }
    }
    println!("{} {total} {longest}", file.len());
}
