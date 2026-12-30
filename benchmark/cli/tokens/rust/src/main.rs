struct Scanner {
    points: Vec<char>,
    at: usize,
}

impl Scanner {
    fn new(text: &str) -> Self {
        Self { points: text.chars().collect(), at: 0 }
    }

    fn peek(&self) -> char {
        self.points.get(self.at).copied().unwrap_or('\0')
    }

    fn sum(&mut self) -> i64 {
        let mut value = self.product();
        loop {
            match self.peek() {
                '+' => {
                    self.at += 1;
                    value += self.product();
                }
                '-' => {
                    self.at += 1;
                    value -= self.product();
                }
                _ => return value,
            }
        }
    }

    fn product(&mut self) -> i64 {
        let mut value = self.factor();
        while self.peek() == '*' {
            self.at += 1;
            value = value * self.factor() % 1_000_003;
        }

        value
    }

    fn factor(&mut self) -> i64 {
        if self.peek() == '(' {
            self.at += 1;
            let value = self.sum();
            self.at += 1;

            return value;
        }
        let mut value = 0;
        while self.peek().is_ascii_digit() {
            value = value * 10 + self.peek() as i64 - 48;
            self.at += 1;
        }

        value
    }
}

fn main() {
    let parts: Vec<String> =
        (0..100_000i64).map(|i| format!("({i}+{}*{})*{}-{}", i % 7, i % 13, i % 5 + 1, i % 11)).collect();
    let text = parts.join("+");
    let mut total = 0;
    for _ in 0..5 {
        total += Scanner::new(&text).sum();
    }
    println!("{} {total}", text.chars().count());
}
