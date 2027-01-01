enum Piece {
    Letter(char),
    Any,
    OneOf(String, bool),
    Repeated(Box<Piece>, usize),
}

impl Piece {
    fn takes(&self, letter: char) -> bool {
        match self {
            Self::Letter(wanted) => *wanted == letter,
            Self::Any => true,
            Self::OneOf(letters, negated) => letters.contains(letter) != *negated,
            Self::Repeated(inner, _) => inner.takes(letter),
        }
    }
}

struct Pattern {
    pieces: Vec<Piece>,
}

impl Pattern {
    fn new(source: &str) -> Self {
        let letters: Vec<char> = source.chars().collect();
        let mut pieces = Vec::new();
        let mut at = 0;
        while at < letters.len() {
            let letter = letters[at];
            at += 1;
            match letter {
                '.' => pieces.push(Piece::Any),
                '*' | '+' => {
                    let last = Box::new(pieces.pop().unwrap());
                    pieces.push(Piece::Repeated(last, usize::from(letter == '+')));
                }
                '[' => {
                    let negated = letters[at] == '^';
                    let mut set = String::new();
                    at += usize::from(negated);
                    while letters[at] != ']' {
                        set.push(letters[at]);
                        at += 1;
                    }
                    at += 1;
                    pieces.push(Piece::OneOf(set, negated));
                }
                letter => pieces.push(Piece::Letter(letter)),
            }
        }
        Self { pieces }
    }

    fn end(&self, letters: &[char], at: usize, piece: usize) -> Option<usize> {
        let Some(wanted) = self.pieces.get(piece) else {
            return Some(at);
        };
        if let Piece::Repeated(inner, least) = wanted {
            let mut most = at;
            while most < letters.len() && inner.takes(letters[most]) {
                most += 1;
            }
            return (at + least..=most).rev().find_map(|stop| self.end(letters, stop, piece + 1));
        }
        if at < letters.len() && wanted.takes(letters[at]) {
            return self.end(letters, at + 1, piece + 1);
        }
        None
    }

    fn matches(&self, text: &str) -> usize {
        let letters: Vec<char> = text.chars().collect();
        let (mut matches, mut at) = (0, 0);
        while at < letters.len() {
            match self.end(&letters, at, 0) {
                Some(end) if end != at => {
                    matches += 1;
                    at = end;
                }
                _ => at += 1,
            }
        }
        matches
    }
}

fn text(words: usize) -> String {
    let known = ["order", "4412", "ships", "to", "ada@example.com", "from", "till-3", "with", "2", "lamps"];
    let mut text = Vec::new();
    let mut seed = 13usize;
    for _ in 0..words {
        seed = seed * 16807 % 2147483647;
        text.push(known[seed % 10]);
    }
    text.join(" ")
}

fn main() {
    let text = text(12000);
    for source in ["[0123456789]+", "[^ ]+@[^ ]+", "or.er", "s[^ ]*s to", "l[aeiou]mps", "t[^ ]*-[0123456789]"] {
        println!("{source}: {}", Pattern::new(source).matches(&text));
    }
}
