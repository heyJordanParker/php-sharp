use std::collections::HashMap;

#[derive(Clone)]
struct Worker {
    name: String,
    team: String,
    age: i64,
    pay: i64,
}

fn main() {
    let teams = ["red", "green", "blue", "amber"];
    let mut x = 13i64;
    let workers: Vec<Worker> = (0..400)
        .map(|i| {
            x = x * 48271 % 2147483647;
            Worker {
                name: format!("worker {i}"),
                team: teams[(x % 4) as usize].to_string(),
                age: x / 4 % 60 + 18,
                pay: x / 240 % 5000,
            }
        })
        .collect();
    let mut told = String::new();
    let mut sum = 0;
    for turn in 0..40 {
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut groups: Vec<Vec<&Worker>> = Vec::new();
        for worker in &workers {
            let place = *places.entry(&worker.team).or_insert(groups.len());
            if place == groups.len() {
                groups.push(Vec::new());
            }
            groups[place].push(worker);
        }
        for members in &groups {
            let paid: i64 = members.iter().filter(|worker| worker.age > 20 + turn).map(|worker| worker.pay).sum();
            let mut oldest = members[0];
            for worker in members {
                if worker.age * 10000 + worker.pay > oldest.age * 10000 + oldest.pay {
                    oldest = worker;
                }
            }
            sum = (sum * 31 + paid + oldest.age) % 1000003;
        }
        let mut sorted: Vec<&Worker> = workers.iter().collect();
        sorted.sort_by(|a, b| a.age.cmp(&b.age).then(b.pay.cmp(&a.pay)));
        let first: Vec<String> =
            sorted[..5].iter().map(|worker| format!("{:.<12}{:>5}", worker.name, worker.pay)).collect();
        told = first.join("|");
    }
    println!("{sum} {told}");
}
