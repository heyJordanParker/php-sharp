struct Worker {
    name: String,
    years: i64,
    team: i64,
}

fn main() {
    let names: Vec<&str> = "mia,leo,ann,tom,eva,max,zoe,ben".split(',').collect();
    let mut workers = Vec::new();
    let mut x = 13i64;
    for _ in 0..3000 {
        x = x * 48271 % 2147483647;
        workers.push(Worker {
            name: format!("{} {}", names[(x % 8) as usize], x / 8 % 90),
            years: x / 800 % 50,
            team: x / 50000 % 9,
        });
    }
    let mut sum = 0;
    for _ in 0..3 {
        workers.sort_by(|one, two| {
            one.team.cmp(&two.team).then_with(|| two.years.cmp(&one.years)).then_with(|| one.name.cmp(&two.name))
        });
        for worker in workers.iter().step_by(100) {
            sum = (sum * 31 + worker.years * 7 + worker.name.chars().count() as i64) % 1000003;
        }
        workers.reverse();
    }
    println!("{} {} {}", sum, workers[0].name, workers[2999].name);
}
