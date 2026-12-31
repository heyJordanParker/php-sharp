use std::collections::HashSet;

fn multiples(step: i64, limit: i64) -> HashSet<i64> {
    let mut found = HashSet::new();
    let mut number = step;
    while number < limit {
        found.insert(number);
        number += step;
    }
    found
}

fn words(seed: i64, count: usize) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut state = seed;
    for _ in 0..count {
        state = state * 16807 % 2147483647;
        found.insert(format!("tag-{}", state % 20000));
    }
    found
}

fn main() {
    let three = multiples(3, 300000);
    let five = multiples(5, 300000);
    let both: HashSet<i64> = three.intersection(&five).copied().collect();
    let either: HashSet<i64> = three.union(&five).copied().collect();
    let without: HashSet<i64> = three.difference(&five).copied().collect();
    println!("{} {} {}", both.len(), either.len(), without.len());
    println!("{} {}", both.is_subset(&three), either.is_subset(&three));
    let sevens: HashSet<i64> = either.iter().filter(|number| **number % 7 == 0).copied().collect();
    println!("{} {}", either.iter().sum::<i64>(), sevens.len());
    let first = words(3, 30000);
    let second = words(8, 30000);
    let shared: HashSet<String> = first.intersection(&second).cloned().collect();
    let all: HashSet<String> = first.union(&second).cloned().collect();
    println!("{} {} {} {}", first.len(), second.len(), shared.len(), all.len());
    let mut sorted: Vec<String> = shared.into_iter().collect();
    sorted.sort();
    println!("{}", sorted[..4].join(" "));
}
