trait Term {
    fn value(&self, names: &[i64]) -> i64;
    fn shown(&self) -> String;
}

struct Name(usize);
struct Number(i64);
struct Sum(Box<dyn Term>, Box<dyn Term>);
struct Product(Box<dyn Term>, Box<dyn Term>);
struct Choice(Box<dyn Term>, Box<dyn Term>);

impl Term for Name {
    fn value(&self, names: &[i64]) -> i64 {
        names[self.0]
    }

    fn shown(&self) -> String {
        format!("v{}", self.0)
    }
}

impl Term for Number {
    fn value(&self, _: &[i64]) -> i64 {
        self.0
    }

    fn shown(&self) -> String {
        self.0.to_string()
    }
}

impl Term for Sum {
    fn value(&self, names: &[i64]) -> i64 {
        self.0.value(names) + self.1.value(names)
    }

    fn shown(&self) -> String {
        format!("({} + {})", self.0.shown(), self.1.shown())
    }
}

impl Term for Product {
    fn value(&self, names: &[i64]) -> i64 {
        self.0.value(names) * self.1.value(names) % 1009
    }

    fn shown(&self) -> String {
        format!("{} * {}", self.0.shown(), self.1.shown())
    }
}

impl Term for Choice {
    fn value(&self, names: &[i64]) -> i64 {
        let left = self.0.value(names);
        if left > 500 { left - 500 } else { self.1.value(names) }
    }

    fn shown(&self) -> String {
        format!("max({}, {})", self.0.shown(), self.1.shown())
    }
}

fn made(seed: i64, depth: i64) -> Box<dyn Term> {
    let next = seed * 48271 % 2147483647;
    if depth == 0 {
        return if next % 3 == 0 { Box::new(Name((next % 4) as usize)) } else { Box::new(Number(next % 50)) };
    }
    let (left, right) = (made(next, depth - 1), made(next + 1, depth - 1));
    match next % 5 {
        0 | 1 => Box::new(Sum(left, right)),
        2 | 3 => Box::new(Product(left, right)),
        _ => Box::new(Choice(left, right)),
    }
}

fn main() {
    let term = made(12345, 9);
    let mut sum = 0;
    for turn in 0..3000i64 {
        sum = (sum + term.value(&[turn % 7, turn % 11, turn % 13, turn % 17])) % 1000003;
    }
    println!("{sum} {}", term.shown().len());
}
