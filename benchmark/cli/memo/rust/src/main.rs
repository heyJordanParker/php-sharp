use std::collections::HashMap;

fn main() {
    let mut known: HashMap<String, i64> = HashMap::new();
    let mut total = 0;
    let mut last = String::new();
    for _ in 0..10 {
        known = HashMap::new();
        for y in 0..100i64 {
            for x in 0..100i64 {
                let ways = if x == 0 || y == 0 {
                    1
                } else {
                    (known.get(&format!("{},{y}", x - 1)).copied().unwrap_or(0)
                        + known.get(&format!("{x},{}", y - 1)).copied().unwrap_or(0))
                        % 1000003
                };
                last = format!("{x},{y}");
                known.insert(last.clone(), ways);
            }
        }
        total += known[&last];
    }
    println!("{total} {}", known.len());
}
