use std::collections::HashMap;

#[derive(Clone)]
struct Pupil {
    number: usize,
    name: String,
    year: usize,
}

#[derive(Clone)]
struct Grade {
    pupil: usize,
    subject: &'static str,
    points: i64,
}

fn pupils(count: usize) -> Vec<Pupil> {
    let names = ["Ada", "Grace", "Linus", "Margaret", "Ken", "Barbara", "Alan"];
    (0..count)
        .map(|number| Pupil {
            number,
            name: format!("{} {number}", names[number * 31 % 7]),
            year: number * 17 % 6 + 1,
        })
        .collect()
}

fn grades(pupils: usize) -> Vec<Grade> {
    let subjects = ["maths", "history", "music", "physics", "art"];
    let mut grades = Vec::new();
    let mut seed = 77i64;
    for pupil in 0..pupils {
        for subject in subjects {
            for _ in 0..4 {
                seed = seed * 16807 % 2147483647;
                grades.push(Grade { pupil, subject, points: seed % 101 });
            }
        }
    }
    grades
}

fn average(grades: &[Grade]) -> f64 {
    if grades.is_empty() {
        return 0.0;
    }
    grades.iter().map(|grade| grade.points).sum::<i64>() as f64 / grades.len() as f64
}

fn grouped<T: Clone, K: std::hash::Hash + Eq + Clone>(items: &[T], key: impl Fn(&T) -> K) -> Vec<(K, Vec<T>)> {
    let mut places: HashMap<K, usize> = HashMap::new();
    let mut groups: Vec<(K, Vec<T>)> = Vec::new();
    for item in items {
        let key = key(item);
        let place = *places.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[place].1.push(item.clone());
    }
    groups
}

fn main() {
    let pupils = pupils(4000);
    let grades = grades(4000);
    let by_number: HashMap<usize, &Pupil> = pupils.iter().map(|pupil| (pupil.number, pupil)).collect();
    let groups = grouped(&grades, |grade| grade.pupil);
    for (subject, given) in grouped(&grades, |grade| grade.subject) {
        let (passed, failed): (Vec<&Grade>, Vec<&Grade>) = given.iter().partition(|grade| grade.points >= 50);
        let mut best = &given[0];
        for grade in &given {
            if grade.points > best.points {
                best = grade;
            }
        }
        let name = by_number.get(&best.pupil).map_or("nobody", |pupil| pupil.name.as_str());
        println!(
            "{subject}: {:.2}, {} passed, {} failed, {name} {}",
            average(&given),
            passed.len(),
            failed.len(),
            best.points
        );
    }
    let averages: Vec<f64> = groups.iter().map(|(_, given)| average(given)).collect();
    let mut ranked: Vec<(&Pupil, f64)> = pupils.iter().zip(averages).collect();
    ranked.sort_by(|one, other| other.1.partial_cmp(&one.1).unwrap());
    for (pupil, average) in ranked.iter().take(5) {
        println!("{} ({}) {average:.3}", pupil.name, pupil.year);
    }
    let by_pupil: HashMap<usize, Vec<Grade>> = groups.into_iter().collect();
    for (year, held) in grouped(&pupils, |pupil| pupil.year) {
        let points: Vec<Grade> = held.iter().flat_map(|pupil| by_pupil[&pupil.number].iter().cloned()).collect();
        println!("year {year}: {} pupils, {:.4}", held.len(), average(&points));
    }
    let steady: Vec<&Pupil> =
        pupils.iter().filter(|pupil| by_pupil[&pupil.number].iter().all(|grade| grade.points >= 5)).collect();
    let first: Vec<&str> = steady.iter().take(3).map(|pupil| pupil.name.as_str()).collect();
    println!("{} never below 5, first {}", steady.len(), first.join(", "));
}
