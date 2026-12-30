use std::fmt::Write;

enum Token {
    Number(i64),
    Name(String),
    Sign(char),
}

struct Lexer {
    letters: Vec<char>,
    at: usize,
}

impl Lexer {
    fn tokens(&mut self) -> Vec<Token> {
        let mut found = Vec::new();
        while self.at < self.letters.len() {
            let letter = self.letters[self.at];
            if letter.is_whitespace() {
                self.at += 1;
            } else if letter.is_numeric() {
                let mut value = 0;
                while self.at < self.letters.len() && self.letters[self.at].is_numeric() {
                    value = value * 10 + i64::from(self.letters[self.at] as u32) - 48;
                    self.at += 1;
                }
                found.push(Token::Number(value));
            } else if letter.is_alphabetic() {
                let mut name = String::new();
                while self.at < self.letters.len() && self.letters[self.at].is_alphabetic() {
                    name.push(self.letters[self.at]);
                    self.at += 1;
                }
                found.push(Token::Name(name));
            } else {
                found.push(Token::Sign(letter));
                self.at += 1;
            }
        }
        found
    }
}

fn main() {
    let mut text = String::new();
    for i in 0..2000 {
        write!(text, "total{} = price * {i} + (count - {}); ", i % 7, i % 13).unwrap();
    }
    let (mut numbers, mut names, mut signs) = (0i64, 0, 0i64);
    for _ in 0..5 {
        for token in (Lexer { letters: text.chars().collect(), at: 0 }).tokens() {
            match token {
                Token::Number(value) => numbers += value,
                Token::Name(name) => names += name.len(),
                Token::Sign(sign) => signs += i64::from(sign as u32),
            }
        }
    }
    println!("{numbers} {names} {signs}");
}
