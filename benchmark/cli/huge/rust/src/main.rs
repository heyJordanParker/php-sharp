use num_bigint::BigUint;

fn main() {
    let (mut a, mut b) = (BigUint::from(0u32), BigUint::from(1u32));
    for _ in 0..20000 {
        let next = &a + &b;
        a = b;
        b = next;
    }
    let digits = a.to_string();
    let power = BigUint::from(3u32).pow(5000) % "1000000000000000003".parse::<BigUint>().unwrap();
    println!("{} {} {power}", digits.len(), &digits[..20]);
}
