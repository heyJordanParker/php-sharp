fn main() {
    let mut edges = Vec::new();
    let mut x = 11i64;
    let count = 400;
    for _ in 0..6000 {
        x = x * 48271 % 2147483647;
        let from = x % count;
        x = x * 48271 % 2147483647;
        edges.push((from, x % count, x % 90 + 1));
    }
    let mut far = vec![1000000000i64; count as usize];
    far[0] = 0;
    let mut turns = 0;
    for _ in 0..count {
        let mut changed = false;
        for &(from, to, cost) in &edges {
            if far[from as usize] + cost < far[to as usize] {
                far[to as usize] = far[from as usize] + cost;
                changed = true;
            }
        }
        turns += 1;
        if !changed {
            break;
        }
    }
    let mut heavy = 0;
    for round in 0..100 {
        heavy += edges.iter().filter(|edge| edge.2 > round && edge.0 != edge.1).count();
    }
    let sum = far.iter().fold(0i64, |sum, distance| (sum * 31 + distance) % 1000000007);
    println!("{turns} {heavy} {sum}");
}
