type Step = Box<dyn Fn(i64) -> i64>;

fn composed(first: &'static Step, second: &'static Step) -> Step {
    Box::new(move |value| second(first(value)))
}

fn main() {
    let mut steps: Vec<Step> = Vec::new();
    for by in 1..=12i64 {
        steps.push(match by % 3 {
            0 => Box::new(move |value| value + by),
            1 => Box::new(move |value| value * by % 1000003),
            _ => Box::new(move |value| value ^ by),
        });
    }
    let steps: &'static [Step] = steps.leak();
    let twice = composed(&steps[0], &steps[1]);
    let mut sum = 0i64;
    for i in 0..200000i64 {
        let mut value = i;
        for step in steps {
            value = step(value);
        }
        sum = (sum + value + twice(i)) % 1000000007;
    }
    println!("{sum}");
}
