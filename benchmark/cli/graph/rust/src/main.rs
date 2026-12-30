fn main() {
    let nodes = 300000;
    let mut edges: Vec<Vec<i64>> = Vec::new();
    let mut seed: i64 = 1;
    for node in 0..nodes {
        let mut next = vec![(node + 1) % nodes];
        for _ in 0..4 {
            seed = seed * 16807 % 2147483647;
            next.push(seed % nodes);
        }
        edges.push(next);
    }
    let mut reached = 0;
    let mut far = 0;
    for start in 0..10 {
        let mut distances: Vec<i64> = vec![-1; nodes as usize];
        let mut queue = vec![start];
        distances[start as usize] = 0;
        let mut at = 0;
        while at < queue.len() {
            let node = queue[at];
            for &other in &edges[node as usize] {
                if distances[other as usize] < 0 {
                    distances[other as usize] = distances[node as usize] + 1;
                    far = far.max(distances[other as usize]);
                    queue.push(other);
                }
            }
            at += 1;
        }
        reached += queue.len();
    }
    println!("{reached} {far}");
}
