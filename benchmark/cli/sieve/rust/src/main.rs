fn main() {
    let limit = 20_000_000usize;
    let mut composite = vec![false; limit + 1];
    let mut primes = 0;
    for i in 2..=limit {
        if composite[i] {
            continue;
        }
        primes += 1;
        for j in (i * i..=limit).step_by(i) {
            composite[j] = true;
        }
    }
    println!("{primes}");
}
