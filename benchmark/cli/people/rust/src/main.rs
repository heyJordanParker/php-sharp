use std::collections::HashMap;

struct Person {
    name: String,
    city: String,
    age: i64,
    income: f64,
}

fn main() {
    let cities = ["Bern", "Oslo", "Rome", "Lima", "Cairo", "Quito", "Seoul", "Hanoi"];
    let mut people = Vec::new();
    let mut x = 11i64;
    for _ in 0..100_000 {
        x = x * 48271 % 2147483647;
        people.push(Person {
            name: format!("person-{}", x % 50000),
            city: cities[(x % 8) as usize].to_string(),
            age: x % 90,
            income: (x % 10000) as f64,
        });
    }
    for round in 0..5 {
        let grown: Vec<&Person> = people.iter().filter(|person| person.age >= 18 + round).collect();
        let mut order: Vec<&str> = Vec::new();
        let mut by_city: HashMap<&str, Vec<&Person>> = HashMap::new();
        for person in &grown {
            by_city
                .entry(&person.city)
                .or_insert_with(|| {
                    order.push(&person.city);
                    Vec::new()
                })
                .push(person);
        }
        for city in &order {
            let members = &by_city[city];
            let total: f64 = members.iter().map(|person| person.income).sum();
            let mut eldest = members[0];
            for member in members {
                if member.age > eldest.age {
                    eldest = member;
                }
            }
            println!("{city} {} {} {}", members.len(), total as i64, eldest.age);
        }
        let mut sorted = grown.clone();
        sorted.sort_by_key(|person| person.age);
        let names: Vec<&str> = sorted.iter().map(|person| person.name.as_str()).take(5).collect();
        let rich = if grown.iter().any(|person| person.income > 9998.5) { "rich" } else { "poor" };
        println!("{} {rich}", names.join(" "));
    }
}
