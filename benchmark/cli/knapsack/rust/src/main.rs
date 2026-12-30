fn main() {
    let (count, room) = (200usize, 10000usize);
    let weights: Vec<usize> = (0..count).map(|i| i * 37 % 91 + 10).collect();
    let values: Vec<i64> = (0..count as i64).map(|i| i * 53 % 97 + 5).collect();
    let mut best = vec![0i64; room + 1];
    for _ in 0..10 {
        for i in 0..count {
            let (weight, value) = (weights[i], values[i]);
            for at in (weight..=room).rev() {
                best[at] = best[at].max(best[at - weight] + value);
            }
        }
    }
    println!("{}", best[room]);
}
