use std::fmt::Write;

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn sum(&mut self) -> i64 {
        let mut value = self.product();
        while self.at < self.text.len() && (self.text[self.at] == b'+' || self.text[self.at] == b'-') {
            let adds = self.text[self.at] == b'+';
            self.at += 1;
            let next = self.product();
            value = if adds { value + next } else { value - next };
        }
        value % 1000003
    }

    fn product(&mut self) -> i64 {
        let mut value = self.one();
        while self.at < self.text.len() && self.text[self.at] == b'*' {
            self.at += 1;
            value = value * self.one() % 1000003;
        }
        value
    }

    fn one(&mut self) -> i64 {
        if self.text[self.at] == b'(' {
            self.at += 1;
            let value = self.sum();
            self.at += 1;
            return value;
        }
        let mut value = 0;
        while self.at < self.text.len() && self.text[self.at].is_ascii_digit() {
            value = value * 10 + i64::from(self.text[self.at] - b'0');
            self.at += 1;
        }
        value
    }
}

fn main() {
    let mut text = String::from("1");
    let mut x = 77i64;
    for _ in 0..3000 {
        x = x * 48271 % 2147483647;
        let number = x % 97 + 1;
        match x % 3 {
            0 => write!(text, "+{number}*2").unwrap(),
            1 => write!(text, "-({number}+4*3)").unwrap(),
            _ => write!(text, "*(7-{number})").unwrap(),
        }
    }
    let mut sum = 0;
    for _ in 0..40 {
        sum += Reader { text: text.as_bytes(), at: 0 }.sum();
    }
    println!("{sum}");
}
