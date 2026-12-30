fn main() {
    let nodes = 100_000i64;
    let mut edges: Vec<Vec<i64>> = vec![Vec::new(); nodes as usize];
    let mut x = 1i64;
    for _ in 0..nodes * 4 {
        x = x * 48271 % 2147483647;
        let from = x % nodes;
        x = x * 48271 % 2147483647;
        let to = x % nodes;
        edges[from as usize].push(to);
        edges[to as usize].push(from);
    }
    let mut depths = vec![-1i64; nodes as usize];
    let mut queue = vec![0i64];
    depths[0] = 0;
    let (mut next, mut total) = (0, 0);
    while next < queue.len() {
        let node = queue[next] as usize;
        next += 1;
        let depth = depths[node];
        total += depth;
        for &to in &edges[node] {
            if depths[to as usize] < 0 {
                depths[to as usize] = depth + 1;
                queue.push(to);
            }
        }
    }
    println!("{} {total}", queue.len());
}
