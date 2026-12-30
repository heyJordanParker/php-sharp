fn main() {
    let n = 10;
    let mut permutation: Vec<i64> = (0..n as i64).collect();
    let mut count = vec![0i64; n];
    let (mut most, mut checksum, mut turn, mut r) = (0i64, 0i64, 0i64, n);
    'run: loop {
        while r != 1 {
            count[r - 1] = r as i64;
            r -= 1;
        }
        let mut working = permutation.clone();
        let mut flips = 0;
        let mut first = working[0];
        while first != 0 {
            working[..=first as usize].reverse();
            flips += 1;
            first = working[0];
        }
        most = most.max(flips);
        checksum += if turn % 2 == 0 { flips } else { -flips };
        loop {
            if r == n {
                break 'run;
            }
            let lead = permutation[0];
            for i in 0..r {
                permutation[i] = permutation[i + 1];
            }
            permutation[r] = lead;
            count[r] -= 1;
            if count[r] > 0 {
                break;
            }
            r += 1;
        }
        turn += 1;
    }
    println!("{checksum} {most}");
}
