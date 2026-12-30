use std::collections::HashMap;
use std::rc::Rc;

enum Term {
    Number(i64),
    Name(String),
    Sum(Rc<Term>, Rc<Term>),
    Product(Rc<Term>, Rc<Term>),
    Negative(Rc<Term>),
}

fn value(term: &Term, names: &HashMap<String, i64>) -> i64 {
    match term {
        Term::Number(value) => *value,
        Term::Name(name) => names.get(name).copied().unwrap_or(0),
        Term::Sum(left, right) => value(left, names) + value(right, names),
        Term::Product(left, right) => value(left, names) * value(right, names) % 1000003,
        Term::Negative(of) => -value(of, names),
    }
}

fn size(term: &Term) -> i64 {
    match term {
        Term::Sum(left, right) | Term::Product(left, right) => 1 + size(left) + size(right),
        Term::Negative(of) => 1 + size(of),
        Term::Number(_) | Term::Name(_) => 1,
    }
}

fn main() {
    let mut term = Rc::new(Term::Number(1));
    for i in 0..12i64 {
        let name = Rc::new(Term::Name(if i % 2 == 0 { "x" } else { "y" }.to_string()));
        let product = Rc::new(Term::Product(term, Rc::new(Term::Number(i % 5 + 1))));
        term = Rc::new(Term::Sum(product, Rc::new(Term::Negative(name))));
        if i % 4 == 3 {
            term = Rc::new(Term::Sum(term.clone(), term));
        }
    }
    let mut sum = 0;
    for i in 0..60000 {
        let names = HashMap::from([("x".to_string(), i % 17), ("y".to_string(), i % 23)]);
        sum = (sum + value(&term, &names)) % 1000000007;
    }
    println!("{sum} {}", size(&term));
}
