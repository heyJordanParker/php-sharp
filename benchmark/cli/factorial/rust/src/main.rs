use num_bigint::BigInt;

fn main() {
    let mut product = BigInt::from(1);
    for i in 2..=2000 {
        product *= i;
    }
    let (mut one, mut two) = (BigInt::from(0), BigInt::from(1));
    for _ in 0..5000 {
        let next = &one + &two;
        one = two;
        two = next;
    }
    println!("{} {} {}", product.to_string().len(), &one.to_string()[..40], product % 1_000_003);
}
