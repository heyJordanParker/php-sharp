use std::collections::HashMap;

fn main() {
    let mut roads: HashMap<String, Vec<String>> = HashMap::new();
    for at in 0..300 {
        let to = [1, 7, 31].iter().map(|step| format!("city{}", (at * 2 + step) % 300)).collect();
        roads.insert(format!("city{at}"), to);
    }
    let mut sum = 0;
    for start in 0..40 {
        let first = format!("city{start}");
        let mut distances: HashMap<&str, i64> = HashMap::new();
        distances.insert(&first, 0);
        let mut queue: Vec<&str> = vec![&first];
        let mut next = 0;
        while next < queue.len() {
            let city = queue[next];
            next += 1;
            let distance = distances[city];
            for other in &roads[city] {
                if !distances.contains_key(other.as_str()) {
                    distances.insert(other, distance + 1);
                    queue.push(other);
                }
            }
            sum += distance;
        }
    }
    println!("{sum}");
}
