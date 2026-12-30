fn main() {
    let mut digits: Vec<i64> = vec![1];
    for by in 2..=700 {
        let mut carry = 0;
        for digit in &mut digits {
            let value = *digit * by + carry;
            *digit = value % 10;
            carry = value / 10;
        }
        while carry > 0 {
            digits.push(carry % 10);
            carry /= 10;
        }
    }
    let shown: String = digits.iter().rev().map(|digit| digit.to_string()).collect();
    println!("{} {} {}", digits.iter().sum::<i64>(), shown.len(), &shown[..20]);
}
