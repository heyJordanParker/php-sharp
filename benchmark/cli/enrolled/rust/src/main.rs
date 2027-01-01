use std::cmp::Reverse;
use std::collections::HashMap;

struct Pupil {
    id: i64,
    name: String,
}

struct Mark {
    pupil: i64,
    value: i64,
}

fn main() {
    let pupils: Vec<Pupil> = (0..300).map(|id| Pupil { id, name: format!("pupil {id}") }).collect();
    let mut x = 7i64;
    let marks: Vec<Mark> = (0..3000)
        .map(|_| {
            x = x * 48271 % 2147483647;
            Mark { pupil: x % 400, value: x / 400 % 11 }
        })
        .collect();
    let mut told = 0;
    for turn in 0..20 {
        let known: HashMap<i64, &Pupil> = pupils.iter().map(|pupil| (pupil.id, pupil)).collect();
        let mut sums: HashMap<i64, i64> = HashMap::new();
        let mut lost = 0;
        for mark in &marks {
            if known.contains_key(&mark.pupil) {
                *sums.entry(mark.pupil).or_insert(0) += mark.value;
            } else {
                lost += 1;
            }
        }
        let sum = |pupil: &&Pupil| sums.get(&pupil.id).copied().unwrap_or(0);
        let mut best: Vec<&Pupil> = pupils.iter().filter(|pupil| sum(pupil) > 50 + turn).collect();
        best.sort_by_key(|pupil| Reverse(sum(pupil)));
        told = (told * 31 + lost + best.len() as i64 * 7 + best[0].name.len() as i64 + best[1].id) % 1000003;
    }
    println!("{told}");
}
