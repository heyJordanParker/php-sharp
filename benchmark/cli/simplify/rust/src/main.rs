enum Term {
    Number(i64),
    Variable(String),
    Sum(Box<Term>, Box<Term>),
    Product(Box<Term>, Box<Term>),
}

use Term::{Number, Product, Sum, Variable};

fn grown(depth: i64, seed: i64) -> Term {
    if depth == 0 {
        return if seed % 3 == 0 { Variable("x".to_owned()) } else { Number(seed % 3 - 1) };
    }
    let left = Box::new(grown(depth - 1, seed * 5 % 1009 + 1));
    let right = Box::new(grown(depth - 1, seed * 7 % 1013 + 2));
    if (seed + depth) % 2 == 0 { Sum(left, right) } else { Product(left, right) }
}

fn simplified(term: &Term) -> Term {
    match term {
        Sum(left, right) => match (simplified(left), simplified(right)) {
            (Number(one), Number(two)) => Number((one + two) % 1009),
            (Number(0), other) | (other, Number(0)) => other,
            (one, two) => Sum(Box::new(one), Box::new(two)),
        },
        Product(left, right) => match (simplified(left), simplified(right)) {
            (Number(one), Number(two)) => Number(one * two % 1009),
            (Number(0), _) | (_, Number(0)) => Number(0),
            (Number(1), other) | (other, Number(1)) => other,
            (one, two) => Product(Box::new(one), Box::new(two)),
        },
        Number(value) => Number(*value),
        Variable(name) => Variable(name.clone()),
    }
}

fn size(term: &Term) -> i64 {
    match term {
        Number(_) | Variable(_) => 1,
        Sum(left, right) | Product(left, right) => 1 + size(left) + size(right),
    }
}

fn value(term: &Term, x: i64) -> i64 {
    match term {
        Number(value) => *value,
        Variable(_) => x,
        Sum(left, right) => (value(left, x) + value(right, x)) % 1009,
        Product(left, right) => value(left, x) * value(right, x) % 1009,
    }
}

fn main() {
    let mut sum = 0;
    for round in 0..40 {
        let term = grown(12, round);
        let simple = simplified(&term);
        sum = (sum * 31 + size(&term) * 7 + size(&simple)) % 1000000007;
        sum += value(&simple, round % 10);
    }
    println!("{sum}");
}
