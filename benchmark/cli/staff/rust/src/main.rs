use std::collections::HashMap;

#[derive(Clone)]
struct Person {
    #[expect(dead_code)]
    id: i64,
    name: String,
    team: String,
    age: i64,
    salary: f64,
    skills: Vec<String>,
}

struct Staff {
    people: Vec<Person>,
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

impl Staff {
    fn teams(&self) -> Vec<String> {
        let mut groups: HashMap<&str, Vec<&Person>> = HashMap::new();
        for person in &self.people {
            groups.entry(&person.team).or_default().push(person);
        }
        let mut lines: Vec<String> = groups
            .iter()
            .map(|(team, people)| {
                let total: f64 = people.iter().map(|person| person.salary).sum();
                let oldest = people.iter().rev().max_by_key(|person| person.age).unwrap();
                format!(
                    "{team}: {} people, {} on average, oldest {}",
                    people.len(),
                    round(total / people.len() as f64),
                    oldest.name
                )
            })
            .collect();
        lines.sort();
        lines
    }

    fn raised(&self, age: i64, percent: f64) -> Vec<Person> {
        self.people
            .iter()
            .map(|person| {
                let mut person = person.clone();
                if person.age > age {
                    person.salary *= 1.0 + percent / 100.0;
                }
                person
            })
            .collect()
    }

    fn best(&self, count: usize) -> Vec<&Person> {
        let mut people: Vec<&Person> = self.people.iter().collect();
        people.sort_by(|one, other| other.salary.total_cmp(&one.salary).then_with(|| one.name.cmp(&other.name)));
        people.truncate(count);
        people
    }

    fn skills(&self) -> Vec<String> {
        let mut counts: Vec<(&str, i64)> = Vec::new();
        let mut places: HashMap<&str, usize> = HashMap::new();
        for skill in self.people.iter().flat_map(|person| &person.skills) {
            let place = *places.entry(skill).or_insert_with(|| {
                counts.push((skill, 0));
                counts.len() - 1
            });
            counts[place].1 += 1;
        }
        counts.sort_by_key(|(_, count)| -count);
        counts.iter().map(|(skill, count)| format!("{skill} {count}")).collect()
    }

    fn split(&self, salary: f64) -> (usize, usize) {
        let (above, below): (Vec<_>, Vec<_>) = self.people.iter().partition(|person| person.salary >= salary);
        (above.len(), below.len())
    }
}

fn people(count: i64) -> Vec<Person> {
    let first = ["Ada", "Bo", "Cleo", "Dan", "Eve", "Finn", "Gus"];
    let last = ["Moss", "Reed", "Stone", "Vale", "West"];
    let teams = ["sales", "support", "design", "build", "finance", "people"];
    let skills = ["sql", "php", "rust", "figma", "excel", "writing", "talks"];
    let mut seed = 9i64;
    (1..=count)
        .map(|id| {
            seed = seed * 16807 % 2147483647;
            let at = seed as usize;
            Person {
                id,
                name: format!("{} {} {}", first[at % 7], last[at % 5], seed % 1000),
                team: teams[at % 6].to_owned(),
                age: seed % 45 + 20,
                salary: (seed % 9000) as f64 + 2500.5,
                skills: vec![skills[at % 7].to_owned(), skills[at % 11 % 7].to_owned()],
            }
        })
        .collect()
}

fn main() {
    let staff = Staff { people: people(100000) };
    for line in staff.teams() {
        println!("{line}");
    }
    let raised = Staff { people: staff.raised(50, 4.5) };
    for person in raised.best(5) {
        println!("{} {} {}", person.name, person.team, round(person.salary));
    }
    for line in raised.skills() {
        println!("{line}");
    }
    let (above, below) = raised.split(8000.0);
    println!("{above} {below}");
}
