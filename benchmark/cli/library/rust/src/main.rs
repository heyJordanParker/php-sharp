use std::collections::BTreeMap;
use std::collections::BinaryHeap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hint::black_box;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::DateTime;
use chrono::Datelike;
use chrono::Days;
use chrono::NaiveDate;
use chrono::TimeDelta;
use chrono::Utc;
use num_bigint::BigInt;
use regex::Regex;
use rust_decimal::Decimal;
use rust_decimal::RoundingStrategy;
use sha2::Digest;
use sha2::Sha256;

fn text(words: i64) -> String {
    let mut text = String::new();
    let mut seed = 1i64;
    for _ in 0..words {
        seed = seed * 16807 % 2147483647;
        if seed % 7 == 0 {
            text += &format!("user{}@example{}.com ", seed % 1000, seed % 10);
        } else {
            text += &format!("word{} ", seed % 5000);
        }
    }
    text
}

fn length(text: &str) -> i64 {
    text.chars().count() as i64
}

fn numbers(count: i64) -> Vec<i64> {
    let mut seed = 1;
    (0..count)
        .map(|_| {
            seed = seed * 16807 % 2147483647;
            seed
        })
        .collect()
}

fn int_parse() -> i64 {
    let texts: Vec<String> = (0..1000).map(|index| (index * 7919 - 1000).to_string()).collect();
    let mut sum = 0;
    for _ in 0..200 {
        for text in &texts {
            sum += text.parse::<i64>().unwrap_or(0);
        }
    }
    sum
}

fn float_parse() -> i64 {
    let texts: Vec<String> = (0..1000).map(|index| format!("{}.{index}", index * 37)).collect();
    let mut sum = 0.0;
    for _ in 0..200 {
        for text in &texts {
            sum += text.parse::<f64>().unwrap_or(0.0);
        }
    }
    sum as i64
}

fn int_text() -> i64 {
    (0..1000000i64).map(|index| length(&(index * 7919).to_string())).sum()
}

fn float_text() -> i64 {
    (0..200000).map(|index| length(&(index as f64 / 8.0).to_string())).sum()
}

fn int_format() -> i64 {
    let grouped = |number: i64| {
        let digits = number.to_string();
        let mut grouped = String::with_capacity(digits.len() * 4 / 3);
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        grouped
    };
    (0..100000i64).map(|index| length(&grouped(index * 7919))).sum()
}

fn int_hex() -> i64 {
    (0..300000i64).map(|index| length(&format!("{:x}", index * 7919))).sum()
}

fn math() -> i64 {
    let mut sum = 0.0;
    for index in 1..=1000000 {
        let x = index as f64 / 1000.0;
        sum += x.sqrt() + x.sin() * x.cos() + x.ln() + x.powf(0.3);
    }
    sum as i64
}

fn decimal() -> i64 {
    let mut total = Decimal::from(0);
    let rate: Decimal = "1.19".parse().unwrap();
    for index in 1..=100000 {
        let price = Decimal::from(index % 1000) + black_box("0.99").parse::<Decimal>().unwrap();
        total += (price * rate).round_dp_with_strategy(2, RoundingStrategy::MidpointNearestEven);
    }
    length(&total.to_string()) + i64::from(total > rate)
}

fn big_integer() -> i64 {
    let mut product = BigInt::from(1);
    for index in 1..=400 {
        product *= BigInt::from(index);
    }
    length(&product.to_string())
}

fn regex_match() -> i64 {
    let pattern = Regex::new(r"^[a-z]+[0-9]+@[a-z0-9]+\.com$").unwrap();
    let text = text(20000);
    let words: Vec<&str> = text.split(' ').collect();
    let mut found = 0;
    for _ in 0..10 {
        found += words.iter().filter(|word| pattern.is_match(word)).count() as i64;
    }
    found
}

fn regex_all() -> i64 {
    let pattern = Regex::new(r"([a-z]+)([0-9]+)@").unwrap();
    pattern.captures_iter(&text(100000)).map(|found| length(&found[2])).sum()
}

fn regex_replace() -> i64 {
    length(&Regex::new("[0-9]+").unwrap().replace_all(&text(100000), "#"))
}

fn letters() -> i64 {
    let mut count = 0;
    for character in text(20000).chars() {
        if character.is_alphabetic() {
            count += 1;
        } else if character.is_numeric() {
            count += 2;
        } else if character.is_whitespace() {
            count += 3;
        }
    }
    count
}

fn split_join() -> i64 {
    let text = text(20000);
    (0..20).map(|_| length(&text.split(' ').collect::<Vec<_>>().join(", "))).sum()
}

fn case() -> i64 {
    let text = text(20000);
    let words: Vec<&str> = text.split(' ').collect();
    let mut sum = 0;
    for _ in 0..10 {
        for word in &words {
            sum += length(&word.to_uppercase()) + length(&word.to_uppercase().to_lowercase());
        }
    }
    sum
}

fn trim() -> i64 {
    let words: Vec<String> = text(20000).split(' ').map(|word| format!("  {word}\n")).collect();
    let mut sum = 0;
    for _ in 0..10 {
        for word in &words {
            sum += length(black_box(word.trim()));
        }
    }
    sum
}

fn index_of() -> i64 {
    let text = text(20000);
    let words: Vec<&str> = text.split(' ').collect();
    let mut sum = 0;
    for _ in 0..10 {
        for word in &words {
            sum += word.find('@').map_or(1, |at| at as i64);
            if word.contains("99") {
                sum += 1;
            }
            if word.starts_with("user") || word.ends_with('7') {
                sum += 1;
            }
        }
    }
    sum
}

fn substring() -> i64 {
    let text = text(20000);
    let words: Vec<&str> = text.split(' ').collect();
    let part = |word: &str, start: usize, end: usize| word.chars().skip(start).take(end - start).collect::<String>();
    let mut sum = 0;
    for _ in 0..10 {
        for word in &words {
            if length(word) > 5 {
                sum += length(&part(word, 2, 5)) + length(&part(word, 1, usize::MAX));
            }
        }
    }
    sum
}

fn characters() -> i64 {
    let text = text(20000);
    let mut count = 0;
    for _ in 0..10 {
        for character in black_box(&text).chars() {
            if character == 'u' || character == '@' {
                count += 1;
            }
        }
    }
    count
}

fn replace() -> i64 {
    let text = text(20000);
    (0..20).map(|_| length(&text.replace("word", "w"))).sum()
}

fn pad() -> i64 {
    (0..200000).map(|index| length(&format!("{index:0>10}"))).sum()
}

fn csv() -> i64 {
    let mut count = 0;
    for index in 0..50000 {
        let record = format!("{index},\"a \"\"quoted\"\" name\",{},plain,\"x, y\"", index * 3);
        let mut reader = csv::ReaderBuilder::new().has_headers(false).buffer_capacity(128).from_reader(record.as_bytes());
        let fields: Vec<String> = reader.records().next().unwrap().unwrap().iter().map(str::to_owned).collect();
        count += fields.len() as i64;
    }
    count
}

fn append() -> i64 {
    let mut sum = 0;
    for _ in 0..100 {
        let mut text = String::new();
        for _ in 0..10000 {
            text += "ab";
            text += black_box("c");
        }
        sum += length(&text);
    }
    sum
}

fn compare() -> i64 {
    let text = text(50000);
    let mut words: Vec<&str> = text.split(' ').collect();
    words.sort();
    length(words[1000]) + words.len() as i64
}

fn bytes() -> Vec<u8> {
    "The quick brown fox jumps over the lazy dog. ".repeat(20000).into_bytes()
}

fn base64() -> i64 {
    let bytes = bytes();
    let mut sum = 0;
    for _ in 0..10 {
        let written = STANDARD.encode(&bytes);
        sum += length(&written) + STANDARD.decode(&written).unwrap().len() as i64;
    }
    sum
}

fn hex() -> i64 {
    let bytes = bytes();
    let mut sum = 0;
    for _ in 0..10 {
        let written = hex::encode(&bytes);
        sum += length(&written) + hex::decode(&written).unwrap().len() as i64;
    }
    sum
}

fn sha256() -> i64 {
    let bytes = bytes();
    let mut sum = 0;
    for _ in 0..10 {
        sum += length(&hex::encode(Sha256::digest(&bytes)));
    }
    for index in 0..50000 {
        sum += length(&hex::encode(Sha256::digest(index.to_string().as_bytes())));
    }
    sum
}

fn epoch_day(date: NaiveDate) -> i64 {
    i64::from(date.num_days_from_ce()) - 719163
}

fn date_parse() -> i64 {
    let texts: Vec<String> = (1..=28).map(|day| format!("2026-02-{day:02}")).collect();
    let mut sum = 0;
    for _ in 0..2000 {
        for text in &texts {
            sum += epoch_day(text.parse::<NaiveDate>().unwrap());
        }
    }
    sum
}

fn date_days() -> i64 {
    let mut date: NaiveDate = "2000-01-01".parse().unwrap();
    for _ in 0..50000 {
        date = black_box(date) + Days::new(1);
    }
    epoch_day(date)
}

fn instant() -> i64 {
    let mut sum = 0;
    for index in 0..20000 {
        let at = DateTime::<Utc>::from_timestamp_millis(index * 86400000).unwrap() + TimeDelta::minutes(index);
        let text = at.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        if text.parse::<DateTime<Utc>>().unwrap() == at {
            sum += length(&text);
        }
    }
    sum
}

fn group() -> i64 {
    let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
    for number in numbers(500000) {
        groups.entry(number % 1000).or_default().push(number);
    }
    groups.iter().map(|(key, held)| key * held.len() as i64).sum()
}

fn distinct() -> i64 {
    let mut seen = HashSet::new();
    let mut kept = numbers(500000);
    kept.iter_mut().for_each(|number| *number %= 100000);
    kept.retain(|number| seen.insert(*number));
    kept.len() as i64
}

fn chunks() -> i64 {
    black_box(numbers(1000000)).chunks(10).map(|chunk| chunk[0]).sum()
}

fn zip() -> i64 {
    let numbers = black_box(numbers(1000000));
    numbers.iter().zip(numbers.iter().rev()).map(|(one, other)| one ^ other).sum()
}

fn fold() -> i64 {
    let numbers = numbers(1000000);
    (0..10).map(|turn| numbers.iter().fold(turn, |total, number| (total * 31 + number) % 1000003)).sum()
}

fn contains() -> i64 {
    let numbers = numbers(2000);
    let mut count = 0;
    for number in 0..5000 {
        if numbers.contains(&(number * 100000)) {
            count += 1;
        }
        count += numbers.iter().position(|held| *held == number).map_or(1, |at| at as i64);
    }
    count
}

fn insert() -> i64 {
    let mut list = Vec::new();
    for index in 0..20000i64 {
        list.insert(list.len() / 2, index);
    }
    let mut sum = 0;
    while !list.is_empty() {
        sum += list.remove(list.len() / 2) * list.len() as i64 % 7;
    }
    sum
}

fn reversed() -> i64 {
    let mut list = numbers(1000000);
    for _ in 0..10 {
        list = black_box(list.iter().rev().copied().collect());
    }
    list[5]
}

fn queue() -> i64 {
    let mut queue = BinaryHeap::new();
    for (order, number) in numbers(200000).into_iter().enumerate() {
        queue.push((std::cmp::Reverse((number % 100000, order)), number));
    }
    let mut sum = 0;
    let mut place = 0;
    while let Some((_, number)) = queue.pop() {
        place += 1;
        sum += number % 100000 * (place % 7);
    }
    sum
}

fn sorted_map() -> i64 {
    let mut map = BTreeMap::new();
    for number in numbers(20000) {
        map.insert(number % 50000, number);
    }
    let mut sum: i64 = map.iter().map(|(key, value)| key ^ value).sum();
    for key in 0..50000 {
        sum += map.range(..=key).next_back().map_or(0, |(key, _)| *key);
    }
    sum
}

fn sets() -> i64 {
    let one: HashSet<i64> = numbers(200000).into_iter().map(|number| number % 50000).collect();
    let other: HashSet<i64> = numbers(100000).into_iter().map(|number| number % 70000).collect();
    let united: HashSet<i64> = one.union(&other).copied().collect();
    let both: HashSet<i64> = one.intersection(&other).copied().collect();
    let left: HashSet<i64> = one.difference(&other).copied().collect();
    united.len() as i64 + both.len() as i64 * 3 + left.len() as i64 * 7
}

fn checked(number: i64) -> Result<i64, String> {
    if number % 10 == 0 { Err("ten".to_owned()) } else { Ok(number) }
}

fn throw() -> i64 {
    (0..100000).map(|index| black_box(checked(index)).unwrap_or_else(|error| length(&error))).sum()
}

fn result() -> i64 {
    (0..1000000).map(|index| checked(index).unwrap_or(3)).sum()
}

fn closure() -> i64 {
    let adder = |more: i64| -> Box<dyn Fn(i64) -> i64> { Box::new(move |number| number + more) };
    let adders: Vec<_> = (0..100).map(adder).collect();
    let mut sum = 0;
    for _ in 0..50000 {
        for adder in &adders {
            sum = adder(sum) % 1000003;
        }
    }
    sum
}

trait Shape {
    fn area(&self) -> f64;
}

struct Round(f64);

struct Square(f64);

impl Shape for Round {
    fn area(&self) -> f64 {
        3.14 * self.0 * self.0
    }
}

impl Shape for Square {
    fn area(&self) -> f64 {
        self.0 * self.0
    }
}

fn interface() -> i64 {
    let shapes: Vec<Box<dyn Shape>> = (0..1000)
        .map(|index| -> Box<dyn Shape> {
            if index % 3 == 0 { Box::new(Round(f64::from(index))) } else { Box::new(Square(f64::from(index))) }
        })
        .collect();
    let mut sum = 0.0;
    for _ in 0..5000 {
        for shape in &shapes {
            sum += shape.area();
        }
    }
    (sum / 1000.0) as i64
}

fn main() {
    let all: [(&str, fn() -> i64); 44] = [
        ("int-parse", int_parse),
        ("float-parse", float_parse),
        ("int-text", int_text),
        ("float-text", float_text),
        ("int-format", int_format),
        ("int-hex", int_hex),
        ("math", math),
        ("big-integer", big_integer),
        ("decimal", decimal),
        ("regex-match", regex_match),
        ("regex-all", regex_all),
        ("regex-replace", regex_replace),
        ("letters", letters),
        ("split-join", split_join),
        ("case", case),
        ("trim", trim),
        ("index-of", index_of),
        ("substring", substring),
        ("characters", characters),
        ("replace", replace),
        ("pad", pad),
        ("csv", csv),
        ("append", append),
        ("compare", compare),
        ("base64", base64),
        ("hex", hex),
        ("sha256", sha256),
        ("date-parse", date_parse),
        ("date-days", date_days),
        ("instant", instant),
        ("group", group),
        ("distinct", distinct),
        ("chunks", chunks),
        ("zip", zip),
        ("fold", fold),
        ("contains", contains),
        ("insert", insert),
        ("reversed", reversed),
        ("queue", queue),
        ("sorted-map", sorted_map),
        ("sets", sets),
        ("throw", throw),
        ("result", result),
        ("closure", closure),
    ];
    let wanted = std::env::args().nth(1);
    for (name, work) in all.into_iter().chain([("interface", interface as fn() -> i64)]) {
        if wanted.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        let start = Instant::now();
        let result = black_box(work());
        println!("{name} {result} {}", start.elapsed().as_micros());
    }
}
