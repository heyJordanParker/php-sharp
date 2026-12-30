use rayon::prelude::*;

fn is_prime(number: i64) -> bool {
    if number < 2 {
        return false;
    }
    let mut by = 2;
    while by * by <= number {
        if number % by == 0 {
            return false;
        }
        by += 1;
    }
    true
}

fn primes(from: i64, to: i64) -> i64 {
    (from..to).filter(|number| is_prime(*number)).count() as i64
}

fn main() {
    let starts: Vec<i64> = (0..256).collect();
    let counts: Vec<i64> = starts.par_iter().map(|start| primes(start * 4000, start * 4000 + 4000)).collect();
    println!("{}", counts.iter().sum::<i64>());
}
