fn main() {
    let count = 180;
    let mut x = 51i64;
    let sizes: Vec<i64> = (0..=count)
        .map(|_| {
            x = x * 48271 % 2147483647;
            x % 60 + 5
        })
        .collect();
    let mut costs = vec![vec![0i64; count]; count];
    for length in 2..=count {
        for from in 0..=count - length {
            let to = from + length - 1;
            let mut best = 9000000000000;
            for at in from..to {
                let cost = costs[from][at] + costs[at + 1][to] + sizes[from] * sizes[at + 1] * sizes[to + 1];
                if cost < best {
                    best = cost;
                }
            }
            costs[from][to] = best;
        }
    }
    println!("{} {}", costs[0][count - 1], costs[10][50]);
}
