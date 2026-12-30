fn main() {
    let mut values: Vec<i64> = Vec::new();
    let mut x = 11i64;
    let mut sum = 0i64;
    for _ in 0..6000 {
        x = x * 48271 % 2147483647;
        values.insert(x as usize % (values.len() + 1), x % 1000);
    }
    for i in 0..4000 {
        x = x * 48271 % 2147483647;
        let at = x as usize % values.len();
        let gone = values.remove(at);
        sum += gone * (i % 7) + values.last().unwrap();
        sum += values.get((x % 4000) as usize).copied().unwrap_or(1);
    }
    let mut few: Vec<i64> = Vec::new();
    for i in 0..300000 {
        if few.len() == 12 {
            sum += few.iter().min().unwrap() + few.last().unwrap();
            few.clear();
        }
        few.push((i * 31 + sum) % 97);
    }
    println!("{} {sum}", values.len());
}
