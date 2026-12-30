use std::collections::HashMap;

enum Token {
    Byte(u8),
    Copy(usize, usize),
}

struct Squeezer<'a> {
    bytes: &'a [u8],
    seen: HashMap<u32, usize>,
}

impl Squeezer<'_> {
    fn tokens(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        let mut at = 0;
        while at < self.bytes.len() {
            let from = self.before(at);
            let length = from.map_or(0, |from| self.shared(from, at));
            if let Some(from) = from
                && length >= 4
            {
                tokens.push(Token::Copy(at - from, length));
                at += length;
            } else {
                tokens.push(Token::Byte(self.bytes[at]));
                at += 1;
            }
        }
        tokens
    }

    fn before(&mut self, at: usize) -> Option<usize> {
        if at + 3 >= self.bytes.len() {
            return None;
        }
        let key = u32::from_be_bytes(self.bytes[at..at + 4].try_into().unwrap());
        self.seen.insert(key, at)
    }

    fn shared(&self, from: usize, at: usize) -> usize {
        let mut length = 0;
        while at + length < self.bytes.len() && self.bytes[from + length] == self.bytes[at + length] && length < 255 {
            length += 1;
        }
        length
    }
}

fn restored(tokens: &[Token]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for token in tokens {
        match *token {
            Token::Byte(value) => bytes.push(value),
            Token::Copy(back, length) => {
                let start = bytes.len() - back;
                for index in 0..length {
                    bytes.push(bytes[start + index]);
                }
            }
        }
    }
    bytes
}

fn text(words: usize) -> String {
    let known = ["order", "ship", "till", "the", "of", "receipt", "counted", "returned", "and", "customer"];
    let mut text = String::new();
    let mut seed = 9usize;
    for _ in 0..words {
        seed = seed * 16807 % 2147483647;
        text.push_str(known[seed % 10]);
        text.push(' ');
        if seed % 17 == 0 {
            text.push_str(&format!("{}\n", seed % 1000));
        }
    }
    text
}

fn main() {
    let bytes = text(60000).into_bytes();
    let tokens = Squeezer { bytes: &bytes, seen: HashMap::new() }.tokens();
    let copies = tokens.iter().filter(|token| matches!(token, Token::Copy(..))).count();
    let back = restored(&tokens);
    println!("{} bytes, {} tokens, {copies} copies", bytes.len(), tokens.len());
    println!("{} {}", back.len(), back == bytes);
}
