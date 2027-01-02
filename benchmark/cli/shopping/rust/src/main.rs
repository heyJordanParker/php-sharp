use std::collections::HashMap;

fn main() {
    let mut prices: HashMap<&str, i64> = HashMap::new();
    let mut names = Vec::new();
    for pair in "apple=30,bread=250,milk=120,rice=310,tea=480,salt=90".split(',') {
        let (name, price) = pair.split_once('=').unwrap();
        prices.insert(name, price.parse().unwrap());
        names.push(name);
    }
    let mut sum = 0;
    let mut last = String::new();
    for turn in 0..5000usize {
        let mut basket: Vec<(&str, i64)> = Vec::new();
        for at in 0..6usize {
            let name = names[(turn * 5 + at * at) % names.len()];
            let more = (at % 3 + 1) as i64;
            match basket.iter_mut().find(|(held, _)| *held == name) {
                Some(held) => held.1 += more,
                None => basket.push((name, more)),
            }
        }
        let mut total = 0;
        let mut lines = Vec::new();
        for (name, count) in &basket {
            let price = prices[name] * count;
            total += if *count > 3 { price * 9 / 10 } else { price };
            lines.push(format!("{count} x {name:<6} {:>7}", format!("{}.{:02}", price / 100, price % 100)));
        }
        sum += total;
        last = format!("{} = {}", lines.join("; "), total);
    }
    println!("{sum} {last}");
}
