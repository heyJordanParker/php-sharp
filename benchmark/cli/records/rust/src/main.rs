use std::collections::HashMap;

struct Sale {
    id: i64,
    city: String,
    amount: i64,
    weekday: i64,
}

struct Total {
    city: String,
    sum: i64,
    most: i64,
}

fn main() {
    let mut lines: Vec<String> = Vec::new();
    let mut seed: i64 = 7;
    for id in 0..300000 {
        seed = seed * 16807 % 2147483647;
        lines.push(format!("{},city {},{},{}", id, seed % 500, seed % 10000, seed % 7));
    }
    let mut sales: Vec<Sale> = Vec::new();
    for line in &lines {
        let parts: Vec<&str> = line.split(',').collect();
        sales.push(Sale {
            id: parts[0].parse().unwrap(),
            city: parts[1].to_owned(),
            amount: parts[2].parse().unwrap(),
            weekday: parts[3].parse().unwrap(),
        });
    }
    sales.sort_by(|a, b| b.amount.cmp(&a.amount));
    let mut totals: HashMap<String, Total> = HashMap::new();
    for sale in &sales {
        match totals.get_mut(&sale.city) {
            Some(total) => {
                total.sum += sale.amount;
                total.most = total.most.max(sale.amount);
            }
            None => {
                let total = Total { city: sale.city.clone(), sum: sale.amount, most: sale.amount };
                totals.insert(sale.city.clone(), total);
            }
        }
    }
    let mut best: Vec<Total> = totals.into_values().collect();
    best.sort_by(|a, b| a.city.cmp(&b.city));
    best.retain(|total| total.most > 9990);
    for total in best.iter().take(5) {
        println!("{} {} {}", total.city, total.sum, total.most);
    }
    println!("{} {} {}", best.len(), sales[0].id, sales.iter().map(|sale| sale.weekday).sum::<i64>());
}
