use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sign {
    Plus,
    Minus,
    Times,
    Over,
    Rest,
    Less,
    Same,
    Is,
    Open,
    Close,
    Begin,
    Finish,
    Stop,
}

impl Sign {
    fn from(text: &str) -> Option<Self> {
        Some(match text {
            "+" => Self::Plus,
            "-" => Self::Minus,
            "*" => Self::Times,
            "/" => Self::Over,
            "%" => Self::Rest,
            "<" => Self::Less,
            "==" => Self::Same,
            "=" => Self::Is,
            "(" => Self::Open,
            ")" => Self::Close,
            "{" => Self::Begin,
            "}" => Self::Finish,
            ";" => Self::Stop,
            _ => return None,
        })
    }
}

enum Token {
    Number(i64),
    Name(String),
    Sign(Sign),
    End,
}

enum Expression {
    Number(i64),
    Name(String),
    Binary(Sign, Box<Expression>, Box<Expression>),
}

enum Statement {
    Assign(String, Expression),
    Print(Expression),
    If(Expression, Vec<Statement>, Vec<Statement>),
    While(Expression, Vec<Statement>),
}

struct Lexer {
    letters: Vec<char>,
    at: usize,
}

impl Lexer {
    fn tokens(mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        while let Some(&letter) = self.letters.get(self.at) {
            if letter.is_whitespace() {
                self.at += 1;
            } else if letter.is_ascii_digit() {
                tokens.push(Token::Number(self.taken(|next| next.is_ascii_digit()).parse().unwrap()));
            } else if letter.is_alphabetic() {
                tokens.push(Token::Name(self.taken(char::is_alphabetic)));
            } else {
                tokens.push(Token::Sign(self.sign(letter)));
            }
        }
        tokens.push(Token::End);
        tokens
    }

    fn sign(&mut self, letter: char) -> Sign {
        self.at += 1;
        if let Some(next) = self.letters.get(self.at)
            && let Some(longer) = Sign::from(&format!("{letter}{next}"))
        {
            self.at += 1;
            return longer;
        }
        Sign::from(&letter.to_string()).unwrap()
    }

    fn taken(&mut self, belongs: impl Fn(char) -> bool) -> String {
        let mut word = String::new();
        while let Some(&letter) = self.letters.get(self.at)
            && belongs(letter)
        {
            word.push(letter);
            self.at += 1;
        }
        word
    }
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn program(&mut self) -> Vec<Statement> {
        let mut statements = Vec::new();
        while !matches!(self.tokens[self.at], Token::End) {
            statements.push(self.statement());
        }
        statements
    }

    fn statement(&mut self) -> Statement {
        let name = self.name();
        match name.as_str() {
            "while" => {
                let condition = self.comparison();
                Statement::While(condition, self.block())
            }
            "if" => {
                let condition = self.comparison();
                let then = self.block();
                let mut otherwise = Vec::new();
                if matches!(&self.tokens[self.at], Token::Name(next) if next == "else") {
                    self.at += 1;
                    otherwise = self.block();
                }
                Statement::If(condition, then, otherwise)
            }
            "print" => {
                let value = self.comparison();
                self.expect(Sign::Stop);
                Statement::Print(value)
            }
            _ => {
                self.expect(Sign::Is);
                let value = self.comparison();
                self.expect(Sign::Stop);
                Statement::Assign(name, value)
            }
        }
    }

    fn block(&mut self) -> Vec<Statement> {
        self.expect(Sign::Begin);
        let mut statements = Vec::new();
        while !self.accepts(Sign::Finish) {
            statements.push(self.statement());
        }
        statements
    }

    fn comparison(&mut self) -> Expression {
        let left = self.sum();
        for sign in [Sign::Less, Sign::Same] {
            if self.accepts(sign) {
                return Expression::Binary(sign, Box::new(left), Box::new(self.sum()));
            }
        }
        left
    }

    fn sum(&mut self) -> Expression {
        let mut left = self.product();
        loop {
            let sign = [Sign::Plus, Sign::Minus].into_iter().find(|sign| self.accepts(*sign));
            let Some(sign) = sign else { return left };
            left = Expression::Binary(sign, Box::new(left), Box::new(self.product()));
        }
    }

    fn product(&mut self) -> Expression {
        let mut left = self.single();
        loop {
            let sign = [Sign::Times, Sign::Over, Sign::Rest].into_iter().find(|sign| self.accepts(*sign));
            let Some(sign) = sign else { return left };
            left = Expression::Binary(sign, Box::new(left), Box::new(self.single()));
        }
    }

    fn single(&mut self) -> Expression {
        if self.accepts(Sign::Open) {
            let inner = self.comparison();
            self.expect(Sign::Close);
            return inner;
        }
        self.at += 1;
        match &self.tokens[self.at - 1] {
            Token::Number(value) => Expression::Number(*value),
            Token::Name(name) => Expression::Name(name.clone()),
            Token::Sign(sign) => panic!("{sign:?} starts no value"),
            Token::End => panic!("the script ends in a value"),
        }
    }

    fn accepts(&mut self, sign: Sign) -> bool {
        let found = matches!(self.tokens[self.at], Token::Sign(found) if found == sign);
        self.at += usize::from(found);
        found
    }

    fn expect(&mut self, sign: Sign) {
        assert!(self.accepts(sign), "the script needs {sign:?}");
    }

    fn name(&mut self) -> String {
        let Token::Name(name) = &self.tokens[self.at] else { panic!("the script needs a name") };
        self.at += 1;
        name.clone()
    }
}

#[derive(Default)]
struct Machine {
    values: HashMap<String, i64>,
    written: Vec<String>,
}

impl Machine {
    fn run(&mut self, statements: &[Statement]) {
        for statement in statements {
            match statement {
                Statement::Assign(name, value) => {
                    let value = self.value(value);
                    self.values.insert(name.clone(), value);
                }
                Statement::Print(value) => self.written.push(self.value(value).to_string()),
                Statement::If(condition, then, otherwise) => {
                    self.run(if self.value(condition) != 0 { then } else { otherwise });
                }
                Statement::While(condition, body) => {
                    while self.value(condition) != 0 {
                        self.run(body);
                    }
                }
            }
        }
    }

    fn value(&self, expression: &Expression) -> i64 {
        match expression {
            Expression::Number(value) => *value,
            Expression::Name(name) => *self.values.get(name).unwrap_or_else(|| panic!("{name} has no value")),
            Expression::Binary(sign, left, right) => {
                let (left, right) = (self.value(left), self.value(right));
                match sign {
                    Sign::Plus => left + right,
                    Sign::Minus => left - right,
                    Sign::Times => left * right,
                    Sign::Over => left.div_euclid(right),
                    Sign::Rest => left % right,
                    Sign::Less => i64::from(left < right),
                    Sign::Same => i64::from(left == right),
                    sign => panic!("{sign:?} joins no values"),
                }
            }
        }
    }
}

fn main() {
    let source = [
        "total = 0;",
        "turn = 1;",
        "while turn < 400000 {",
        "    if turn % 3 == 0 { total = total + turn * 2; } else { total = total - (turn % 5); }",
        "    turn = turn + 1;",
        "}",
        "print total;",
        "print turn / 7;",
    ]
    .join("\n");
    let tokens = Lexer { letters: source.chars().collect(), at: 0 }.tokens();
    let program = Parser { tokens, at: 0 }.program();
    let mut machine = Machine::default();
    machine.run(&program);
    for line in machine.written {
        println!("{line}");
    }
}
