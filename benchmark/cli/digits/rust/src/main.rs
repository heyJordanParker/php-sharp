fn main() {
    let mut sum = 0i64;
    let mut perfect = 0;
    for number in 1..400000i64 {
        let mut left = number;
        let mut digits = 0;
        let mut mirrored = 0;
        while left > 0 {
            digits += left % 10;
            mirrored = mirrored * 10 + left % 10;
            left /= 10;
        }
        sum += digits;
        perfect += i64::from(mirrored == number);
    }
    println!("{sum} {perfect}");
}
