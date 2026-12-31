#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Name,
    Number,
    Text,
    Sign,
    Comment,
}

impl Kind {
    fn value(self) -> &'static str {
        match self {
            Kind::Name => "name",
            Kind::Number => "number",
            Kind::Text => "text",
            Kind::Sign => "sign",
            Kind::Comment => "comment",
        }
    }
}

struct Token {
    kind: Kind,
    text: String,
    line: usize,
}

struct Lexer {
    letters: Vec<char>,
    at: usize,
    line: usize,
}

impl Lexer {
    fn tokens(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        while self.at < self.letters.len() {
            let letter = self.letters[self.at];
            if letter == '\n' {
                self.line += 1;
                self.at += 1;
            } else if letter.is_whitespace() {
                self.at += 1;
            } else if letter.is_alphabetic() || letter == '_' {
                tokens.push(self.token(Kind::Name, |next| next.is_alphanumeric() || next == '_'));
            } else if letter.is_numeric() {
                tokens.push(self.token(Kind::Number, |next| next.is_numeric() || next == '.'));
            } else if letter == '#' {
                tokens.push(self.token(Kind::Comment, |next| next != '\n'));
            } else if letter == '"' {
                tokens.push(self.quoted());
            } else {
                tokens.push(Token { kind: Kind::Sign, text: letter.to_string(), line: self.line });
                self.at += 1;
            }
        }
        tokens
    }

    fn token(&mut self, kind: Kind, goes_on: impl Fn(char) -> bool) -> Token {
        let mut text = String::new();
        while self.at < self.letters.len() && goes_on(self.letters[self.at]) {
            text.push(self.letters[self.at]);
            self.at += 1;
        }
        Token { kind, text, line: self.line }
    }

    fn quoted(&mut self) -> Token {
        let mut text = String::new();
        self.at += 1;
        while self.at < self.letters.len() && self.letters[self.at] != '"' {
            text.push(self.letters[self.at]);
            self.at += 1;
        }
        self.at += 1;
        Token { kind: Kind::Text, text, line: self.line }
    }
}

fn main() {
    let lines: Vec<String> = (0..6000)
        .map(|index| match index % 4 {
            0 => format!("let total_{index} = price * {index}.5 + (tax - 3);"),
            1 => format!("# the {index}th comment says nothing"),
            2 => format!("print(\"line {index}\", total_{}, größe);", index - 2),
            _ => "    if (a <= b && c != 10) { return a[0]; }".to_string(),
        })
        .collect();
    let letters = lines.join("\n").chars().collect();
    let tokens = Lexer { letters, at: 0, line: 1 }.tokens();
    let mut kinds: Vec<Kind> = Vec::new();
    for token in &tokens {
        if !kinds.contains(&token.kind) {
            kinds.push(token.kind);
        }
    }
    for kind in kinds {
        let held: Vec<&Token> = tokens.iter().filter(|token| token.kind == kind).collect();
        let length: usize = held.iter().map(|token| token.text.chars().count()).sum();
        println!("{}: {} of {length} letters", kind.value(), held.len());
    }
    let last = tokens.last().unwrap();
    println!("{} on line {}", last.text, last.line);
}
