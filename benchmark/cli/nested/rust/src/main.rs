use std::collections::HashMap;

fn main() {
    let mut visits: HashMap<String, HashMap<i64, i64>> = HashMap::new();
    let mut x = 9i64;
    for _ in 0..300000 {
        x = x * 48271 % 2147483647;
        let days = visits.entry(format!("page-{}", x % 300)).or_default();
        *days.entry(x / 1000 % 30).or_insert(0) += 1;
    }
    let mut best = 0;
    let mut sum = 0;
    for (page, days) in &visits {
        for (day, count) in days {
            sum = (sum + day * count + page.len() as i64) % 1000000007;
            best = best.max(*count);
        }
    }
    println!("{} {best} {sum}", visits.len());
}
