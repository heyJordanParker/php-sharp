trait Node {
    fn value(&self) -> i64;
}

struct Number(i64);

struct Operation {
    sign: char,
    left: Box<dyn Node>,
    right: Box<dyn Node>,
}

impl Node for Number {
    fn value(&self) -> i64 {
        self.0
    }
}

impl Node for Operation {
    fn value(&self) -> i64 {
        match self.sign {
            '+' => self.left.value() + self.right.value(),
            '-' => self.left.value() - self.right.value(),
            _ => self.left.value() * self.right.value(),
        }
    }
}

struct Parser {
    signs: Vec<char>,
    at: usize,
}

impl Parser {
    fn whole(&mut self) -> Box<dyn Node> {
        let mut left = self.product();
        while self.at < self.signs.len() && (self.signs[self.at] == '+' || self.signs[self.at] == '-') {
            let sign = self.signs[self.at];
            self.next();
            left = Box::new(Operation { sign, left, right: self.product() });
        }
        left
    }

    fn product(&mut self) -> Box<dyn Node> {
        let mut left = self.single();
        while self.at < self.signs.len() && self.signs[self.at] == '*' {
            self.next();
            left = Box::new(Operation { sign: '*', left, right: self.single() });
        }
        left
    }

    fn single(&mut self) -> Box<dyn Node> {
        if self.signs[self.at] == '(' {
            self.next();
            let inner = self.whole();
            self.next();
            return inner;
        }
        let mut number = 0;
        while self.at < self.signs.len() && self.signs[self.at].is_ascii_digit() {
            number = number * 10 + self.signs[self.at] as i64 - 48;
            self.at += 1;
        }
        self.skip();
        Box::new(Number(number))
    }

    fn next(&mut self) {
        self.at += 1;
        self.skip();
    }

    fn skip(&mut self) {
        while self.at < self.signs.len() && self.signs[self.at] == ' ' {
            self.at += 1;
        }
    }
}

fn main() {
    let mut texts = Vec::new();
    for index in 0..1000 {
        texts.push(format!(
            "({} + 3) * 12 - (7 * {} + (4 - 2) * 5) * 2 + {}",
            index,
            index % 10,
            index * 3
        ));
    }
    let mut total = 0;
    for _ in 0..300 {
        for text in &texts {
            total += Parser { signs: text.chars().collect(), at: 0 }.whole().value();
        }
    }
    println!("{total}");
}
