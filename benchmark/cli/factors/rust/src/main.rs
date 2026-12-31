use num_bigint::BigInt;

fn factorial(number: i64) -> BigInt {
    let mut product = BigInt::from(1);
    for factor in 2..=number {
        product *= BigInt::from(factor);
    }
    product
}

fn fibonacci(number: i64) -> BigInt {
    let mut before = BigInt::from(0);
    let mut current = BigInt::from(1);
    for _ in 1..number {
        let next = &before + &current;
        before = current;
        current = next;
    }
    current
}

fn power(base: &BigInt, exponent: &BigInt, modulus: &BigInt) -> BigInt {
    let two = BigInt::from(2);
    let zero = BigInt::from(0);
    let mut result = BigInt::from(1);
    let mut square = base % modulus;
    let mut left = exponent.clone();
    while left > zero {
        if &left % &two != zero {
            result = &result * &square % modulus;
        }
        square = &square * &square % modulus;
        left = &left / &two;
    }
    result
}

fn main() {
    let shown = factorial(1000).to_string();
    println!("{} digits, {}", shown.len(), &shown[..20]);
    let shown = fibonacci(5000).to_string();
    println!("{} digits, {}", shown.len(), &shown[..20]);
    let prime: BigInt = "170141183460469231731687303715884105727".parse().unwrap();
    let mut sum = BigInt::from(0);
    for index in 2..12 {
        sum += power(&BigInt::from(index), &(&prime - BigInt::from(1 + index)), &prime);
    }
    println!("{sum}");
}
