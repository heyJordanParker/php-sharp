use std::collections::HashSet;

fn main() {
    let mut even: HashSet<i64> = HashSet::new();
    let mut third: HashSet<i64> = HashSet::new();
    for i in 0..40000 {
        even.insert(i * 2);
        third.insert(i * 3);
    }
    let mut sum = 0i64;
    for round in 0..10 {
        let both: HashSet<i64> = even.intersection(&third).copied().collect();
        let either: HashSet<i64> = even.union(&third).copied().collect();
        let alone: HashSet<i64> = even.difference(&third).copied().collect();
        sum += both.len() as i64 + either.len() as i64 * 3 + alone.len() as i64 * 7;
        sum += i64::from(both.is_subset(&even));
        sum += alone.iter().map(|value| value % 10).sum::<i64>();
        even.insert(round * 2 + 1);
    }
    println!("{sum}");
}
