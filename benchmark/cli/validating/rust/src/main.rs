use std::collections::HashMap;

fn problems(name: &str, age: &str, mail: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if name.trim().is_empty() {
        problems.push("name is missing".to_string());
    } else if name.chars().count() > 20 {
        problems.push(format!("name is {} too long", name.chars().count() - 20));
    }
    match age.parse::<i64>() {
        Err(_) => problems.push(format!("age \"{age}\" is no number")),
        Ok(number) if !(18..=120).contains(&number) => problems.push(format!("age {number} is out of range")),
        Ok(_) => {}
    }
    match mail.find('@') {
        Some(at) if at > 0 && mail[at + 1..].contains('.') => {}
        _ => problems.push("mail is not valid".to_string()),
    }
    problems
}

fn main() {
    let names = ["Ann", "", "Bartholomew the Very Long", "Cid"];
    let ages = ["31", "x", "7", "", "99", "200"];
    let mails = ["a@b.test", "nobody", "@c.test", "d@e", "f.g@h.i.test"];
    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut good = 0;
    for turn in 0..20000 {
        let problems = problems(names[turn % 4], ages[turn % 6], mails[turn % 5]);
        if problems.is_empty() {
            good += 1;
        }
        for problem in problems {
            *counts.entry(problem).or_insert(0) += 1;
        }
    }
    println!("{} {} {}", good, counts.len(), counts.values().sum::<i64>());
}
