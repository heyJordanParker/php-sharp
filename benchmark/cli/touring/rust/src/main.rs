fn main() {
    let cities = 15usize;
    let mut x = 31i64;
    let mut far = Vec::new();
    for _ in 0..cities {
        let mut row = Vec::new();
        for _ in 0..cities {
            x = x * 48271 % 2147483647;
            row.push(x % 90 + 10);
        }
        far.push(row);
    }
    let all = 1usize << cities;
    let mut best = vec![vec![1000000i64; cities]; all];
    best[1][0] = 0;
    for been in (1..all).step_by(2) {
        for at in 0..cities {
            let so = best[been][at];
            if so == 1000000 {
                continue;
            }
            for to in 1..cities {
                if been & 1 << to == 0 {
                    let next = been | 1 << to;
                    let way = so + far[at][to];
                    if way < best[next][to] {
                        best[next][to] = way;
                    }
                }
            }
        }
    }
    let shortest = (1..cities).map(|at| best[all - 1][at] + far[at][0]).min().unwrap();
    println!("{shortest}");
}
