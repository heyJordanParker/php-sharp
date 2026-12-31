use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
enum Value {
    Number(i64),
    Symbol(Rc<str>),
    Items(Rc<Vec<Value>>),
    Lambda(Rc<Lambda>),
    Nothing,
}

struct Lambda {
    parameters: Vec<Rc<str>>,
    body: Value,
    scope: Rc<Scope>,
}

struct Scope {
    values: RefCell<HashMap<Rc<str>, Value>>,
    outer: Option<Rc<Scope>>,
}

impl Scope {
    fn new(outer: Option<Rc<Scope>>) -> Rc<Scope> {
        Rc::new(Scope { values: RefCell::default(), outer })
    }

    fn define(&self, name: &Rc<str>, value: Value) {
        self.values.borrow_mut().insert(name.clone(), value);
    }

    fn read(&self, name: &str) -> Value {
        let mut scope = Some(self);
        while let Some(held) = scope {
            if let Some(value) = held.values.borrow().get(name) {
                return value.clone();
            }
            scope = held.outer.as_deref();
        }
        panic!("{name} is not defined");
    }
}

struct Parser {
    tokens: Vec<String>,
    at: usize,
}

impl Parser {
    fn new(source: &str) -> Parser {
        let spaced = source.replace('(', " ( ").replace(')', " ) ");
        let tokens = spaced.split(' ').filter(|token| !token.is_empty()).map(str::to_string).collect();
        Parser { tokens, at: 0 }
    }

    fn next(&mut self) -> Value {
        let token = self.tokens[self.at].clone();
        self.at += 1;
        if token == "(" {
            let mut items = Vec::new();
            while self.tokens[self.at] != ")" {
                items.push(self.next());
            }
            self.at += 1;
            return Value::Items(Rc::new(items));
        }
        match token.parse() {
            Ok(number) => Value::Number(number),
            Err(_) => Value::Symbol(token.into()),
        }
    }
}

#[derive(Clone, Copy)]
enum Word {
    Define,
    Lambda,
    If,
    Plus,
    Minus,
    Times,
    Less,
}

impl Word {
    fn of(name: &str) -> Option<Word> {
        Some(match name {
            "define" => Word::Define,
            "lambda" => Word::Lambda,
            "if" => Word::If,
            "+" => Word::Plus,
            "-" => Word::Minus,
            "*" => Word::Times,
            "<" => Word::Less,
            _ => return None,
        })
    }
}

#[derive(Default)]
struct Machine {
    calls: i64,
}

impl Machine {
    fn run(&mut self, code: &Value, scope: &Rc<Scope>) -> Value {
        match code {
            Value::Symbol(name) => scope.read(name),
            Value::Items(items) => self.form(items, scope),
            Value::Number(_) | Value::Lambda(_) | Value::Nothing => code.clone(),
        }
    }

    fn form(&mut self, items: &[Value], scope: &Rc<Scope>) -> Value {
        if let Value::Symbol(name) = &items[0]
            && let Some(word) = Word::of(name)
        {
            return self.special(word, items, scope);
        }
        let values: Vec<Value> = items[1..].iter().map(|item| self.run(item, scope)).collect();
        let called = self.run(&items[0], scope);
        self.call(called, values)
    }

    fn call(&mut self, called: Value, values: Vec<Value>) -> Value {
        let Value::Lambda(lambda) = called else { panic!("That is no function") };
        self.calls += 1;
        let scope = Scope::new(Some(lambda.scope.clone()));
        for (parameter, value) in lambda.parameters.iter().zip(values) {
            scope.define(parameter, value);
        }
        self.run(&lambda.body, &scope)
    }

    fn special(&mut self, word: Word, items: &[Value], scope: &Rc<Scope>) -> Value {
        match word {
            Word::Define => {
                if let Value::Symbol(name) = &items[1] {
                    let value = self.run(&items[2], scope);
                    scope.define(name, value);
                }
                Value::Nothing
            }
            Word::Lambda => {
                let mut parameters = Vec::new();
                if let Value::Items(names) = &items[1] {
                    for name in names.iter() {
                        if let Value::Symbol(name) = name {
                            parameters.push(name.clone());
                        }
                    }
                }
                Value::Lambda(Rc::new(Lambda { parameters, body: items[2].clone(), scope: scope.clone() }))
            }
            Word::If => {
                let taken = if self.number(&items[1], scope) != 0 { &items[2] } else { &items[3] };
                self.run(taken, scope)
            }
            Word::Plus => Value::Number(self.number(&items[1], scope) + self.number(&items[2], scope)),
            Word::Minus => Value::Number(self.number(&items[1], scope) - self.number(&items[2], scope)),
            Word::Times => Value::Number(self.number(&items[1], scope) * self.number(&items[2], scope) % 1000003),
            Word::Less => Value::Number((self.number(&items[1], scope) < self.number(&items[2], scope)) as i64),
        }
    }

    fn number(&mut self, code: &Value, scope: &Rc<Scope>) -> i64 {
        match self.run(code, scope) {
            Value::Number(value) => value,
            _ => panic!("That is no number"),
        }
    }
}

fn main() {
    let source = "(define fib (lambda (n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2))))))\
        (define factorial (lambda (n) (if (< n 1) 1 (* n (factorial (- n 1))))))\
        (define adder (lambda (by) (lambda (n) (+ n by))))\
        (define twice (lambda (f n) (f (f n))))\
        (fib 23) (factorial 500) (twice (adder 21) 0)";
    let mut parser = Parser::new(source);
    let mut machine = Machine::default();
    let scope = Scope::new(None);
    while parser.at < parser.tokens.len() {
        let code = parser.next();
        if let Value::Number(value) = machine.run(&code, &scope) {
            println!("{value}");
        }
    }
    println!("{} calls", machine.calls);
}
