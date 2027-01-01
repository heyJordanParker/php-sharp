struct Dice {
    state: i64,
}

impl Dice {
    fn next(&mut self) -> f64 {
        self.state = self.state * 48271 % 2147483647;
        self.state as f64 / 2147483647.0
    }
}

fn main() {
    let mut dice = Dice { state: 2024 };
    let (mut inside, mut sum, mut squares) = (0, 0.0, 0.0);
    for _ in 0..300000 {
        let x = dice.next();
        let y = dice.next();
        if x * x + y * y <= 1.0 {
            inside += 1;
        }
        let value = (-2.0 * (1.0 - x).ln()).sqrt() * (6.283185307179586 * y).cos();
        sum += value;
        squares += value * value;
    }
    let mean = sum / 300000.0;
    println!("{inside} {} {}", (mean * 100000.0) as i64, ((squares / 300000.0 - mean * mean) * 10000.0) as i64);
}
