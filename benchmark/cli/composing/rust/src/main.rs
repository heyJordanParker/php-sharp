fn adds(by: i64) -> Box<dyn Fn(i64) -> i64> {
    Box::new(move |value| value + by)
}

fn scales(by: i64) -> Box<dyn Fn(i64) -> i64> {
    Box::new(move |value| value * by % 1000003)
}

fn main() {
    let steps: Vec<Box<dyn Fn(i64) -> i64>> =
        (1..=12).map(|i| if i % 2 == 0 { adds(i * 7) } else { scales(i + 2) }).collect();
    let mut sum = 0;
    for i in 0..30000 {
        let value = steps.iter().fold(i, |value, step| step(value));
        sum = (sum + value) % 1000003;
    }
    println!("{sum}");
}
