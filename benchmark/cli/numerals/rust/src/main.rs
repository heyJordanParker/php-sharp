use std::collections::HashMap;

fn main() {
    let signs = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"),
        (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let worth: HashMap<char, i64> =
        HashMap::from([('I', 1), ('V', 5), ('X', 10), ('L', 50), ('C', 100), ('D', 500), ('M', 1000)]);
    let mut letters = 0;
    let mut sum = 0i64;
    for _ in 0..10 {
        for number in 1..4000 {
            let mut left = number;
            let mut numeral = String::new();
            for (value, sign) in signs {
                while left >= value {
                    numeral.push_str(sign);
                    left -= value;
                }
            }
            letters += numeral.len();
            let mut before = 0;
            for sign in numeral.chars() {
                let value = worth.get(&sign).copied().unwrap_or(0);
                sum += if value > before { value - 2 * before } else { value };
                before = value;
            }
        }
    }
    println!("{letters} {sum}");
}
