use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write;
use std::hint::black_box;
use std::time::Instant;

use tokio::io::AsyncBufReadExt;

fn counted(limit: i64) -> impl Iterator<Item = i64> {
    0..limit
}

fn squares(numbers: impl Iterator<Item = i64>) -> impl Iterator<Item = i64> {
    numbers.map(|number| number * number % 1009)
}

fn generator() -> i64 {
    squares(counted(3_000_000)).sum()
}

async fn doubled(number: i64) -> i64 {
    number * 2
}

async fn summed(limit: i64) -> i64 {
    let mut sum = 0;
    for number in 0..limit {
        sum += doubled(number).await % 7;
    }
    sum
}

#[derive(Debug)]
struct Deep(#[expect(dead_code)] String);

fn deep(depth: i64) -> Result<i64, Deep> {
    if depth == 0 {
        return Err(Deep("deep".to_owned()));
    }
    Ok(deep(depth - 1)? + 1)
}

fn unwind() -> i64 {
    let mut sum = 0;
    for turn in 0..50_000 {
        match deep(black_box(10)) {
            Ok(found) => sum += found,
            Err(_) => sum += turn % 3,
        }
        sum += 1;
    }
    sum
}

fn divided(number: i64, by: i64) -> (i64, i64) {
    (number / by, number % by)
}

fn tuple() -> i64 {
    let mut sum = 0;
    for number in 0..20_000_000 {
        let (whole, rest) = divided(number, 7 + (number & 3));
        sum += whole ^ rest;
    }
    sum
}

struct Node {
    value: i64,
    next: Option<Box<Node>>,
}

fn linked() -> i64 {
    let mut first: Option<Box<Node>> = None;
    for value in 0..1_000_000 {
        first = Some(Box::new(Node { value, next: first }));
    }
    let mut sum = 0;
    for turn in 0..5 {
        let mut at = &first;
        while let Some(node) = at {
            sum += node.value ^ turn;
            at = &node.next;
        }
    }
    while let Some(mut node) = first {
        first = node.next.take();
    }
    sum
}

#[derive(Clone, Copy)]
struct Point {
    x: i64,
    y: i64,
}

fn with() -> i64 {
    let mut point = Point { x: 1, y: 2 };
    for turn in 0..50_000_000 {
        point = Point { x: point.y + 1, y: point.x ^ turn };
    }
    point.x + point.y
}

thread_local! {
    static OPENED: Cell<i64> = const { Cell::new(0) };
}

struct Account {
    balance: i64,
}

impl Account {
    fn new() -> Self {
        OPENED.set(OPENED.get() + 1);
        Self { balance: 0 }
    }

    fn label(&self) -> String {
        format!("account {}", self.balance)
    }

    fn pay(&mut self, amount: i64) {
        self.balance += amount;
    }
}

fn accounts() -> i64 {
    let mut accounts: Vec<Account> = (0..1000).map(|_| Account::new()).collect();
    for turn in 0..10_000 {
        for account in &mut accounts {
            account.pay(turn & 15);
        }
    }
    OPENED.get() + accounts.iter().map(|account| account.balance + account.label().chars().count() as i64).sum::<i64>()
}

fn grid() -> i64 {
    let mut grid: Vec<Vec<i64>> = (0..1000).map(|row| (0..1000).map(|column| row * column % 100).collect()).collect();
    for _ in 0..10 {
        for row in 1..999 {
            for column in 1..999 {
                grid[row][column] =
                    (grid[row - 1][column] + grid[row + 1][column] + grid[row][column - 1] + grid[row][column + 1])
                        % 100;
            }
        }
    }
    grid.iter().flatten().sum()
}

fn chain() -> i64 {
    let numbers: Vec<i64> = (0..1_000_000).map(|index| index * 7919 % 1_000_003).collect();
    (0..10)
        .map(|turn| {
            numbers
                .iter()
                .filter(|&&number| number % 3 == turn % 3)
                .map(|&number| number * 2)
                .filter(|&number| number > 1000)
                .sum::<i64>()
        })
        .sum()
}

fn sorted_by() -> i64 {
    let mut seed = 1;
    let mut points: Vec<Point> = (0..300_000)
        .map(|_| {
            seed = seed * 16807 % 2147483647;
            Point { x: seed % 1000, y: seed }
        })
        .collect();
    points.sort_by_key(|point| point.x);
    points.iter().step_by(1000).fold(0, |sum, point| (sum * 31 + point.y) % 1_000_000_007)
}

fn text_keys() -> i64 {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for index in 0..1_000_000 {
        *counts.entry(format!("key-{}", index % 5000)).or_insert(0) += 1;
    }
    counts.iter().map(|(key, count)| key.chars().count() as i64 * count).sum()
}

#[derive(Clone, Copy)]
enum Colour {
    Red,
    Green,
    Blue,
    White,
    Black,
}

impl Colour {
    fn try_from(text: &str) -> Option<Self> {
        Some(match text {
            "red" => Self::Red,
            "green" => Self::Green,
            "blue" => Self::Blue,
            "white" => Self::White,
            "black" => Self::Black,
            _ => return None,
        })
    }
}

fn enum_from() -> i64 {
    let names: Vec<String> =
        ["red", "green", "pink", "blue", "white", "black", "none"].iter().map(|name| (*name).to_owned()).collect();
    let mut sum = 0;
    for index in 0..5_000_000 {
        if let Some(found) = Colour::try_from(&names[index % 7]) {
            sum += match found {
                Colour::Red => 1,
                Colour::Green => 2,
                Colour::Blue => 3,
                Colour::White => 5,
                Colour::Black => 7,
            };
        }
    }
    sum
}

fn lines() -> String {
    let mut text = String::new();
    for line in 0..200_000 {
        let _ = writeln!(text, "{line},name {},{}", line % 1000, line * 31 % 977);
    }
    text
}

async fn file_write() -> i64 {
    let file = tempfile::NamedTempFile::new().unwrap();
    tokio::fs::write(file.path(), lines()).await.unwrap();
    tokio::fs::metadata(file.path()).await.unwrap().len() as i64
}

async fn file_lines() -> i64 {
    let file = tempfile::NamedTempFile::new().unwrap();
    tokio::fs::write(file.path(), lines()).await.unwrap();
    let mut sum = 0;
    for _ in 0..5 {
        let text = tokio::fs::read_to_string(file.path()).await.unwrap();
        for line in text.lines() {
            let fields: Vec<&str> = line.split(',').collect();
            sum += fields[2].parse::<i64>().unwrap_or(0) + fields[1].chars().count() as i64;
        }
    }
    sum
}

async fn file_lazily() -> i64 {
    let file = tempfile::NamedTempFile::new().unwrap();
    tokio::fs::write(file.path(), lines()).await.unwrap();
    let mut sum = 0;
    for _ in 0..5 {
        let opened = tokio::fs::File::open(file.path()).await.unwrap();
        let mut lines = tokio::io::BufReader::new(opened).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            sum += line.chars().count() as i64;
        }
    }
    sum
}

async fn measured(name: &str, work: impl Future<Output = i64>) {
    if std::env::args().nth(1).is_some_and(|only| only != name) {
        return;
    }
    let start = Instant::now();
    let result = black_box(work.await);
    println!("{name} {result} {}", start.elapsed().as_micros());
}

#[tokio::main]
async fn main() {
    measured("generator", async { generator() }).await;
    measured("await", summed(black_box(2_000_000))).await;
    measured("unwind", async { unwind() }).await;
    measured("tuple", async { tuple() }).await;
    measured("linked", async { linked() }).await;
    measured("with", async { with() }).await;
    measured("accounts", async { accounts() }).await;
    measured("grid", async { grid() }).await;
    measured("chain", async { chain() }).await;
    measured("sorted-by", async { sorted_by() }).await;
    measured("text-keys", async { text_keys() }).await;
    measured("enum-from", async { enum_from() }).await;
    measured("file-write", file_write()).await;
    measured("file-lines", file_lines()).await;
    measured("file-lazily", file_lazily()).await;
}
