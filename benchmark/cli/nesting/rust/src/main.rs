use std::collections::HashMap;

fn main() {
    let regions = ["north", "south", "east", "west"];
    let goods = ["tea", "salt", "rope", "iron", "wool"];
    let mut sold: HashMap<String, HashMap<String, i64>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut x = 29i64;
    for _ in 0..60000 {
        x = x * 48271 % 2147483647;
        let region = regions[(x % 4) as usize];
        let good = goods[(x / 4 % 5) as usize];
        if !sold.contains_key(region) {
            sold.insert(region.to_string(), HashMap::new());
            order.push(region.to_string());
        }
        *sold.get_mut(region).unwrap().entry(good.to_string()).or_insert(0) += x / 20 % 100;
    }
    let told: Vec<String> = order
        .iter()
        .map(|region| {
            let (good, count) = sold[region].iter().max_by_key(|(_, count)| **count).unwrap();
            format!("{region}:{good}={count}")
        })
        .collect();
    println!("{}", told.join(" "));
}
