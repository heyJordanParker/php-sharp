fn main() {
    let limit = 20_000_000usize;
    let mut composite = vec![false; limit + 1];
    let mut primes = 0;
    for number in 2..=limit {
        if composite[number] {
            continue;
        }
        primes += 1;
        let mut multiple = number * number;
        while multiple <= limit {
            composite[multiple] = true;
            multiple += number;
        }
    }
    println!("{primes}");
}
