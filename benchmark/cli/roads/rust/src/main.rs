fn main() {
    let size = 220;
    let mut x = 7i64;
    let mut far: Vec<Vec<i64>> = Vec::new();
    for from in 0..size {
        let mut row = Vec::new();
        for to in 0..size {
            x = x * 48271 % 2147483647;
            row.push(if from == to { 0 } else if x % 10 < 3 { x % 1000 + 1 } else { 1000000 });
        }
        far.push(row);
    }
    for over in 0..size {
        for from in 0..size {
            for to in 0..size {
                let way = far[from][over] + far[over][to];
                if way < far[from][to] {
                    far[from][to] = way;
                }
            }
        }
    }
    let sum: i64 = far.iter().map(|row| row.iter().sum::<i64>()).sum();
    println!("{sum}");
}
