use std::collections::HashMap;

fn main() {
    let size = 4000i64;
    let mut users: HashMap<String, Vec<String>> = HashMap::new();
    let mut needs: HashMap<String, i64> = HashMap::new();
    let mut names = Vec::new();
    let mut x = 23i64;
    for i in 0..size {
        let name = format!("package-{i}");
        needs.entry(name.clone()).or_insert(0);
        for _ in 0..4 {
            x = x * 48271 % 2147483647;
            if i == 0 || x % 5 == 0 {
                continue;
            }
            users.entry(format!("package-{}", x % i)).or_default().push(name.clone());
            *needs.get_mut(&name).unwrap() += 1;
        }
        names.push(name);
    }
    let mut ready: Vec<String> = names.into_iter().filter(|name| needs[name] == 0).collect();
    let (mut sum, mut at) = (0i64, 0usize);
    while at < ready.len() {
        sum = (sum * 31 + (ready[at].len() * at) as i64) % 1000003;
        if let Some(users) = users.get(&ready[at]) {
            for user in users {
                let left = needs.get_mut(user).unwrap();
                *left -= 1;
                if *left == 0 {
                    ready.push(user.clone());
                }
            }
        }
        at += 1;
    }
    println!("{} {sum} {}", ready.len(), ready[ready.len() - 1]);
}
