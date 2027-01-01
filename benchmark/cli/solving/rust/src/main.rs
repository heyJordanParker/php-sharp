fn main() {
    const SIZE: usize = 40;
    let mut x = 23i64;
    let mut told = 0.0;
    for _ in 0..12 {
        let mut rows: Vec<Vec<f64>> = (0..SIZE)
            .map(|_| {
                (0..=SIZE)
                    .map(|_| {
                        x = x * 48271 % 2147483647;
                        (x % 200) as f64 / 10.0 - 9.0
                    })
                    .collect()
            })
            .collect();
        for at in 0..SIZE {
            let mut best = at;
            for i in at + 1..SIZE {
                if rows[i][at] * rows[i][at] > rows[best][at] * rows[best][at] {
                    best = i;
                }
            }
            rows.swap(at, best);
            let (above, below) = rows.split_at_mut(at + 1);
            let first = &above[at];
            for row in below {
                let by = row[at] / first[at];
                for j in at..=SIZE {
                    row[j] -= by * first[j];
                }
            }
        }
        let mut found = vec![0.0; SIZE];
        for i in (0..SIZE).rev() {
            let mut sum = rows[i][SIZE];
            for j in i + 1..SIZE {
                sum -= rows[i][j] * found[j];
            }
            found[i] = sum / rows[i][i];
        }
        told += found[0] + found[SIZE - 1];
    }
    println!("{}", (told * 1000.0) as i64);
}
