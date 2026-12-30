use std::cmp::Reverse;
use std::collections::BinaryHeap;

struct Road {
    to: usize,
    length: i64,
}

fn main() {
    let count = 50000;
    let mut roads: Vec<Vec<Road>> = Vec::new();
    let mut seed: usize = 9;
    for from in 0..count {
        let mut next = vec![Road { to: (from + 1) % count, length: 100 }];
        for _ in 0..4 {
            seed = seed * 16807 % 2147483647;
            next.push(Road { to: seed % count, length: (seed % 97 + 1) as i64 });
        }
        roads.push(next);
    }
    let mut best = vec![1000000000i64; count];
    best[0] = 0;
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((0i64, 0usize)));
    while let Some(Reverse((_, at))) = queue.pop() {
        let far = best[at];
        for road in &roads[at] {
            let there = far + road.length;
            if there < best[road.to] {
                best[road.to] = there;
                queue.push(Reverse((there, road.to)));
            }
        }
    }
    println!("{}", best.iter().sum::<i64>());
}
