fn find(parents: &mut [usize], mut at: usize) -> usize {
    while parents[at] != at {
        parents[at] = parents[parents[at]];
        at = parents[at];
    }
    at
}

fn main() {
    let size = 20000i64;
    let mut edges = Vec::new();
    let mut x = 9i64;
    for _ in 0..80000 {
        x = x * 48271 % 2147483647;
        let from = x % size;
        x = x * 48271 % 2147483647;
        edges.push((x % 100000, from as usize, (x / 7 % size) as usize));
    }
    let mut parents: Vec<usize> = (0..size as usize).collect();
    let mut sum = 0;
    let mut joined = 0;
    edges.sort_by_key(|edge| edge.0);
    for (weight, from, to) in edges {
        let one = find(&mut parents, from);
        let two = find(&mut parents, to);
        if one != two {
            parents[one] = two;
            sum += weight;
            joined += 1;
        }
    }
    println!("{joined} {sum}");
}
