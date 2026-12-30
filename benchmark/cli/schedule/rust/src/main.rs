use std::collections::HashMap;

struct Job {
    name: String,
    cost: i64,
    after: Vec<String>,
}

fn main() {
    let mut jobs = Vec::new();
    let mut x = 3i64;
    for i in 0..1500 {
        let mut after = Vec::new();
        for _ in 0..3 {
            x = x * 48271 % 2147483647;
            if i > 0 {
                after.push(format!("job{}", x % i));
            }
        }
        jobs.push(Job { name: format!("job{i}"), cost: x % 50 + 1, after });
    }
    let mut sum = 0i64;
    for _ in 0..10 {
        let mut waits: HashMap<&str, i64> = HashMap::new();
        let mut followers: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut costs: HashMap<&str, i64> = HashMap::new();
        for job in &jobs {
            let mut names: Vec<&str> = Vec::new();
            for name in &job.after {
                if !names.contains(&name.as_str()) {
                    names.push(name);
                }
            }
            waits.insert(&job.name, names.len() as i64);
            costs.insert(&job.name, job.cost);
            for name in names {
                followers.entry(name).or_default().push(&job.name);
            }
        }
        let mut ready: Vec<&str> =
            jobs.iter().filter(|job| waits[job.name.as_str()] == 0).map(|job| job.name.as_str()).collect();
        let mut ends: HashMap<&str, i64> = HashMap::new();
        let mut done = 0;
        while done < ready.len() {
            let name = ready[done];
            done += 1;
            let end = ends.get(name).copied().unwrap_or(0) + costs[name];
            sum = (sum + end) % 1000000007;
            for &next in followers.get(name).map_or(&[][..], |found| found) {
                let known = ends.entry(next).or_insert(0);
                *known = (*known).max(end);
                let left = waits.get_mut(next).unwrap();
                *left -= 1;
                if *left == 0 {
                    ready.push(next);
                }
            }
        }
    }
    println!("{sum}");
}
