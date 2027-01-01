fn main() {
    let mut sum = 0;
    for turn in 1..=40i64 {
        let mut rows: Vec<Vec<i64>> = vec![vec![1]];
        for row in 1..60 {
            let above = &rows[row - 1];
            let mut line = vec![1];
            for i in 1..row {
                line.push((above[i - 1] + above[i]) % (1000 + turn));
            }
            line.push(1);
            rows.push(line);
        }
        sum = (sum * 31 + rows.iter().map(|row| row.iter().sum::<i64>()).sum::<i64>() + rows[59][30]) % 1000003;
    }
    println!("{sum}");
}
