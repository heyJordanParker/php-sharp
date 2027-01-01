use std::collections::HashMap;

fn parsed(query: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for pair in query.split('&') {
        match pair.split_once('=') {
            None => found.insert(pair.to_string(), String::new()),
            Some((name, value)) => found.insert(name.to_string(), value.replace('+', " ")),
        };
    }
    found
}

fn main() {
    let mut x = 47i64;
    let mut sum = 0;
    for _ in 0..6000 {
        x = x * 48271 % 2147483647;
        let query = format!("page={}&name=some+one+{}&sort=price&debug&limit={}", x % 50, x % 7, x % 100);
        let found = parsed(&query);
        let page: i64 = found.get("page").map_or("1", |page| page).parse().unwrap();
        sum = (sum * 31 + page + found.get("name").map_or(0, |name| name.len() as i64) + found.len() as i64) % 1000003;
        if found.contains_key("debug") && found.get("sort") == found.get("name") {
            sum += 1;
        }
    }
    println!("{sum}");
}
