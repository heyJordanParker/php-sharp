use regex::Regex;
use std::collections::BTreeMap;

struct Scrubber {
    email: Regex,
    address: Regex,
    card: Regex,
    request: Regex,
    codes: BTreeMap<String, i64>,
}

impl Scrubber {
    fn new() -> Scrubber {
        Scrubber {
            email: Regex::new(r"[\w.]+@[\w.]+\.\w+").unwrap(),
            address: Regex::new(r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b").unwrap(),
            card: Regex::new(r"\b(\d{4})-\d{4}-\d{4}-(\d{4})\b").unwrap(),
            request: Regex::new(r"^(GET|POST) (\S+) (\d{3})").unwrap(),
            codes: BTreeMap::new(),
        }
    }

    fn clean(&mut self, line: &str) -> String {
        if let Some(found) = self.request.captures(line) {
            *self.codes.entry(found[3].to_string()).or_insert(0) += 1;
        }
        let named = self.email.replace_all(line, "<email>");
        let placed = self.address.replace_all(&named, "<ip>");
        self.card.replace_all(&placed, "$1-****-****-$2").into_owned()
    }
}

fn line(index: usize) -> String {
    match index % 4 {
        0 => format!("GET /orders/{index} 200 from 10.0.{}.{} in {} ms", index % 256, index % 200, index % 90),
        1 => format!("POST /login {} for user{index}@shop.example.com", if index % 3 == 0 { 401 } else { 302 }),
        2 => format!("payment with {}-1234-5678-{} accepted", 1000 + index % 9000, 1000 + index % 777),
        _ => format!("worker {} finished job {index} without a word", index % 16),
    }
}

fn main() {
    let mut scrubber = Scrubber::new();
    let mut length = 0;
    let mut last = String::new();
    for index in 0..60000 {
        let clean = scrubber.clean(&line(index));
        length += clean.len();
        if index % 20001 < 4 {
            last.push_str(&clean);
            last.push('\n');
        }
    }
    print!("{last}");
    for (code, count) in &scrubber.codes {
        println!("{code}: {count}");
    }
    println!("{length}");
}
