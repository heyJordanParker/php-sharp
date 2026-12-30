fn ackermann(m: i64, n: i64) -> i64 {
    if m == 0 {
        n + 1
    } else if n == 0 {
        ackermann(m - 1, 1)
    } else {
        ackermann(m - 1, ackermann(m, n - 1))
    }
}

fn moves(disks: i64, from: i64, to: i64, over: i64) -> i64 {
    if disks == 0 { 0 } else { moves(disks - 1, from, over, to) + 1 + moves(disks - 1, over, to, from) }
}

fn collatz(limit: i64) -> i64 {
    let (mut longest, mut best) = (0, 0);
    for start in 1..limit {
        let (mut steps, mut n) = (0, start);
        while n != 1 {
            n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
            steps += 1;
        }
        if steps > longest {
            longest = steps;
            best = start;
        }
    }
    best
}

fn main() {
    let mut sum = 0;
    for i in 0..40 {
        sum += ackermann(2, i % 9 + 60);
    }
    println!("{sum} {} {}", moves(16, 0, 2, 1), collatz(60000));
}
