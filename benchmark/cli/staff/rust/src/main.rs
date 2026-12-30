use std::collections::{HashMap, HashSet};

struct Person {
    name: String,
    team: String,
    age: i64,
    pay: f64,
}

fn main() {
    let teams = ["blue", "green", "red", "white", "black"];
    let mut people = Vec::new();
    let mut x = 17i64;
    for _ in 0..20000 {
        x = x * 48271 % 2147483647;
        people.push(Person {
            name: format!("person {}", x % 5000),
            team: teams[(x % 5) as usize].to_owned(),
            age: x % 50 + 18,
            pay: (x % 9000) as f64 / 2.0,
        });
    }
    let mut sum = 0;
    let mut paid = 0.0;
    for round in 0..5 {
        let ending = round.to_string();
        let mut chosen: Vec<&Person> =
            people.iter().filter(|person| person.age > 20 + round && person.name.ends_with(&ending)).collect();
        chosen.sort_by(|a, b| b.pay.total_cmp(&a.pay));
        chosen.truncate(200);
        let mut groups: HashMap<&str, Vec<&Person>> = HashMap::new();
        for person in chosen {
            groups.entry(&person.team).or_default().push(person);
        }
        for (team, members) in groups {
            let oldest = members.iter().max_by_key(|person| person.age).unwrap();
            sum += oldest.age * team.len() as i64 + members.len() as i64;
            paid += members.iter().map(|person| person.pay).sum::<f64>();
        }
        let mut seen = HashSet::new();
        let mut names: Vec<&str> =
            people.iter().map(|person| person.name.as_str()).filter(|name| seen.insert(*name)).collect();
        names.sort();
        sum += names.len() as i64 + names[round as usize * 7].len() as i64;
        sum += i64::from(people.iter().any(|person| person.pay > 4499.0));
        sum += people.iter().find(|person| person.age == 67).map_or(0, |person| person.age);
    }
    println!("{sum} {paid}");
}
