use std::collections::HashMap;
use std::collections::HashSet;

fn main() {
    let mut balances: HashMap<String, i64> = HashMap::new();
    let mut x = 41i64;
    for _ in 0..120000 {
        x = x * 48271 % 2147483647;
        *balances.entry(format!("account {}", x % 5000)).or_insert(0) += x % 201 - 100;
        if x % 97 == 0 {
            balances.remove(&format!("account {}", x / 97 % 5000));
        }
    }
    let rich: HashMap<String, i64> =
        balances.iter().filter(|(_, balance)| **balance > 200).map(|(name, balance)| (name.clone(), *balance)).collect();
    let poor: HashMap<String, i64> =
        balances.iter().filter(|(_, balance)| **balance < -200).map(|(name, balance)| (name.clone(), *balance)).collect();
    let total: i64 = balances.values().sum();
    let mut names: Vec<&String> = rich.keys().collect();
    names.sort_unstable();
    let mut sum = 0i64;
    for name in names {
        sum = (sum * 31 + rich[name] + name.chars().count() as i64) % 1_000_000_007;
    }
    let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
    for balance in balances.values() {
        groups.entry(balance.abs() / 50).or_default().push(*balance);
    }
    let kinds: HashSet<i64> = groups.keys().copied().collect();
    println!("{} {} {} {total} {sum} {}", balances.len(), rich.len(), poor.len(), kinds.len());
}
