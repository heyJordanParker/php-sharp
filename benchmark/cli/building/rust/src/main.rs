use std::collections::HashMap;

fn main() {
    let mut names: Vec<String> = Vec::new();
    let mut needs: HashMap<String, Vec<String>> = HashMap::new();
    let mut x = 23i64;
    for i in 0..12000i64 {
        let mut before = Vec::new();
        for _ in 0..3 {
            if i > 0 {
                x = x * 48271 % 2147483647;
                before.push(format!("part{}", x % i));
            }
        }
        names.push(format!("part{i}"));
        needs.insert(format!("part{i}"), before);
    }
    let mut waits: HashMap<&str, usize> = HashMap::new();
    let mut feeds: HashMap<&str, Vec<&str>> = HashMap::new();
    for name in &names {
        let before = &needs[name];
        waits.insert(name, before.len());
        for other in before {
            feeds.entry(other).or_default().push(name);
        }
    }
    let mut ready: Vec<&str> = names.iter().map(String::as_str).filter(|name| waits[name] == 0).collect();
    let mut sum = 0usize;
    let mut order = 0;
    while let Some(name) = ready.pop() {
        order += 1;
        sum = (sum * 31 + name.len() * order) % 1000000007;
        for next in feeds.get(name).into_iter().flatten() {
            let left = waits.get_mut(next).unwrap();
            *left -= 1;
            if *left == 0 {
                ready.push(next);
            }
        }
    }
    println!("{order} {sum}");
}
