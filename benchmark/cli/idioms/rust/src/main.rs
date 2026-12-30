use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::fmt::Write;
use std::time::Instant;

fn queue() -> i64 {
    let mut queue = VecDeque::from([1i64]);
    let (mut seen, mut sum) = (0, 0);
    while let Some(next) = queue.pop_front() {
        seen += 1;
        sum += next;
        if seen < 60000 {
            queue.push_back(next * 7 % 100003);
            if next % 2 == 0 {
                queue.push_back(next + 1);
            }
        }
    }
    sum
}

fn grid() -> i64 {
    let mut grid = vec![vec![0i64; 300]; 300];
    for turn in 0..20 {
        for y in 1..299 {
            for x in 1..299 {
                grid[y][x] = (grid[y - 1][x] + grid[y + 1][x] + grid[y][x - 1] + x as i64 + turn) % 1000;
            }
        }
    }
    grid.iter().map(|row| row.iter().sum::<i64>()).sum()
}

fn walked(path: &[i64], left: usize) -> i64 {
    if left == 0 {
        return i64::from(path.iter().sum::<i64>() % 7 == 0);
    }
    let mut found = 0;
    for step in 1..=4 {
        let mut next = path.to_vec();
        next.push(step);
        found += walked(&next, left - 1);
    }
    found
}

fn paths() -> i64 {
    walked(&[], 8)
}

fn orders(numbers: &[i64]) -> Vec<Vec<i64>> {
    if numbers.len() < 2 {
        return vec![numbers.to_vec()];
    }
    let mut found = Vec::new();
    for (index, number) in numbers.iter().enumerate() {
        let mut others = numbers.to_vec();
        others.remove(index);
        for order in orders(&others) {
            let mut whole = vec![*number];
            whole.extend(order);
            found.push(whole);
        }
    }
    found
}

fn permutations() -> i64 {
    orders(&[1, 2, 3, 4, 5, 6, 7, 8]).iter().map(|order| order[0] * order[7]).sum()
}

fn sets() -> i64 {
    let mut seen: HashSet<i64> = HashSet::new();
    for turn in 0..60 {
        let more: HashSet<i64> = (0..200).map(|number| (turn * 131 + number * 17) % 5000).collect();
        seen = seen.union(&more).copied().collect();
    }
    let even: HashSet<i64> = seen.iter().copied().filter(|number| number % 2 == 0).collect();
    seen.len() as i64 * 10000 + even.intersection(&seen).count() as i64
}

struct Account {
    owner: String,
    balance: i64,
    moves: Vec<i64>,
}

impl Account {
    fn after(mut self, amount: i64) -> Self {
        self.moves.push(amount);
        Self { owner: self.owner, balance: self.balance + amount, moves: self.moves }
    }
}

fn accounts() -> i64 {
    let mut accounts: HashMap<String, Account> = HashMap::new();
    for step in 0..60000i64 {
        let owner = format!("owner {}", step * 7 % 400);
        let before =
            accounts.remove(&owner).unwrap_or_else(|| Account { owner: owner.clone(), balance: 0, moves: Vec::new() });
        accounts.insert(owner, before.after(step % 100 - 40));
    }
    accounts.values().map(|account| account.balance + account.moves.len() as i64).sum()
}

fn counts() -> i64 {
    let mut counts: HashMap<String, HashMap<i64, i64>> = HashMap::new();
    for step in 0..100000 {
        *counts.entry(format!("day {}", step % 30)).or_default().entry(step % 24).or_default() += 1;
    }
    counts.values().map(|hours| hours.values().map(|count| count * count).sum::<i64>()).sum()
}

fn joined(one: &[i64], other: &[i64]) -> Vec<i64> {
    let mut joined = Vec::new();
    let (mut left, mut right) = (0, 0);
    while left < one.len() && right < other.len() {
        if one[left] <= other[right] {
            joined.push(one[left]);
            left += 1;
        } else {
            joined.push(other[right]);
            right += 1;
        }
    }
    joined.extend_from_slice(&one[left..]);
    joined.extend_from_slice(&other[right..]);
    joined
}

fn merged() -> i64 {
    let mut parts: Vec<Vec<i64>> =
        (0..512).map(|part| (0..64).map(|number| part * 7 + number * 512).collect()).collect();
    while parts.len() > 1 {
        parts = parts.chunks_exact(2).map(|pair| joined(&pair[0], &pair[1])).collect();
    }
    parts[0].len() as i64 + parts[0][1000]
}

fn quick(numbers: &[i64]) -> Vec<i64> {
    if numbers.len() < 2 {
        return numbers.to_vec();
    }
    let pivot = numbers[numbers.len() / 2];
    let less: Vec<i64> = numbers.iter().copied().filter(|number| *number < pivot).collect();
    let same: Vec<i64> = numbers.iter().copied().filter(|number| *number == pivot).collect();
    let more: Vec<i64> = numbers.iter().copied().filter(|number| *number > pivot).collect();
    let mut whole = quick(&less);
    whole.extend(same);
    whole.extend(quick(&more));
    whole
}

fn splitting() -> i64 {
    let mut list = vec![5, 3, 9];
    for number in 0..3000 {
        let mut next = list[..list.len().min(40)].to_vec();
        next.push(number * 7919 % 1000);
        list = quick(&next);
    }
    list[3]
}

fn report() -> i64 {
    let (mut text, mut lines) = (String::new(), 0);
    for line in 0..60000 {
        writeln!(text, "line {line}: ok").unwrap();
        lines += 1;
    }
    text.chars().count() as i64 + lines
}

fn reversed() -> i64 {
    let mut sum = 0;
    for word in 0..20000 {
        let text = format!("word number {word}");
        let reversed: String = text.chars().rev().collect();
        sum += if reversed == text { 1 } else { reversed.chars().count() as i64 };
    }
    sum
}

fn titles() -> i64 {
    let mut sum = 0;
    for word in 0..20000 {
        let title = format!("the old bridge over river {word}")
            .split(' ')
            .map(|part| {
                let mut letters = part.chars();
                letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" ");
        sum += title.chars().count() as i64;
    }
    sum
}

struct Tree {
    name: String,
    size: i64,
    children: Vec<Tree>,
}

impl Tree {
    fn new(name: String, size: i64) -> Self {
        Self { name, size, children: Vec::new() }
    }

    fn total(&self) -> i64 {
        self.size + self.children.iter().map(Tree::total).sum::<i64>()
    }

    fn paths(&self, above: &str) -> Vec<String> {
        let path = format!("{above}/{}", self.name);
        let mut paths = vec![path.clone()];
        for child in &self.children {
            paths.extend(child.paths(&path));
        }
        paths
    }
}

fn tree() -> i64 {
    let mut root = Tree::new("root".to_owned(), 1);
    for folder in 0..60 {
        let mut middle = Tree::new(format!("folder {folder}"), folder);
        for file in 0..100 {
            middle.children.push(Tree::new(format!("file {file}"), file));
        }
        root.children.push(middle);
    }
    root.total() + root.paths("").iter().map(|path| path.chars().count() as i64).sum::<i64>()
}

fn sorted() -> i64 {
    let mut people: Vec<(String, i64)> =
        (0..20000).map(|person| (format!("name {}", person * 7919 % 5000), person * 31 % 90)).collect();
    people.sort_by(|one, other| one.0.cmp(&other.0).then(one.1.cmp(&other.1)));
    people[777].1 * 1000 + people[7777].1
}

fn query() -> i64 {
    let mut sum = 0;
    for request in 0..20000 {
        let text = format!("page={request}&sort=name&from=2024-01-01&dir=up");
        let mut values: HashMap<String, String> = HashMap::new();
        for pair in text.split('&') {
            let (name, value) = pair.split_once('=').unwrap();
            values.insert(name.to_owned(), value.to_owned());
        }
        sum += values.get("page").map_or(0, |page| page.len() as i64) + values.len() as i64;
    }
    sum
}

fn palindromes() -> i64 {
    let mut count = 0;
    for number in 0..100000 {
        let digits = number.to_string();
        let digits = digits.as_bytes();
        let (mut left, mut right) = (0, digits.len() - 1);
        while left < right && digits[left] == digits[right] {
            left += 1;
            right -= 1;
        }
        count += i64::from(left >= right);
    }
    count
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Spot {
    x: i64,
    y: i64,
}

impl Spot {
    fn moved(self, right: i64, down: i64) -> Self {
        Self { x: self.x + right, y: self.y + down }
    }
}

fn flood() -> i64 {
    let mut seen: HashSet<Spot> = HashSet::new();
    let mut queue = VecDeque::from([Spot { x: 0, y: 0 }]);
    while let Some(spot) = queue.pop_front() {
        for (right, down) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = spot.moved(right, down);
            if next.x < 0 || next.y < 0 || next.x > 120 || next.y > 120 || next.x * next.y % 7 == 3 {
                continue;
            }
            if seen.insert(next) {
                queue.push_back(next);
            }
        }
    }
    seen.len() as i64
}

fn keyed() -> i64 {
    let mut steps: HashMap<(i64, i64), i64> = HashMap::new();
    for x in 0..200 {
        for y in 0..200 {
            let left = steps.get(&(x - 1, y)).copied().unwrap_or(0);
            let up = steps.get(&(x, y - 1)).copied().unwrap_or(1);
            steps.insert((x, y), (left + up) % 1000007);
        }
    }
    steps[&(199, 199)]
}

trait Shape {
    fn area(&self) -> f64;
}

struct Circle(f64);
struct Rectangle(f64, f64);
struct Triangle(f64, f64);

impl Shape for Circle {
    fn area(&self) -> f64 {
        3.14159 * self.0 * self.0
    }
}

impl Shape for Rectangle {
    fn area(&self) -> f64 {
        self.0 * self.1
    }
}

impl Shape for Triangle {
    fn area(&self) -> f64 {
        self.0 * self.1 / 2.0
    }
}

fn shapes() -> i64 {
    let shapes: Vec<Box<dyn Shape>> = (0..3000)
        .map(|shape| {
            let size = f64::from(shape % 10 + 1);
            match shape % 3 {
                0 => Box::new(Circle(size)) as Box<dyn Shape>,
                1 => Box::new(Rectangle(size, size + 1.0)),
                _ => Box::new(Triangle(size, 2.0)),
            }
        })
        .collect();
    let mut total = 0.0;
    for _ in 0..100 {
        for shape in &shapes {
            total += shape.area();
        }
    }
    total as i64
}

fn half(number: i64) -> Result<i64, String> {
    if number % 2 == 1 {
        return Err(format!("{number} is odd"));
    }
    Ok(number / 2)
}

fn thrown() -> i64 {
    let mut sum = 0;
    for number in 0..40000 {
        match half(number) {
            Ok(half) => sum += half,
            Err(problem) => sum += problem.len() as i64,
        }
    }
    sum
}

fn updated() -> i64 {
    let mut spots: Vec<Spot> = (0..1000).map(|x| Spot { x, y: 0 }).collect();
    for _ in 0..200 {
        for at in 0..spots.len() {
            spots[at] = spots[at].moved(1, at as i64 % 3);
        }
    }
    spots.iter().map(|spot| spot.x * 3 + spot.y).sum()
}

fn piped() -> i64 {
    let steps: Vec<Box<dyn Fn(i64) -> i64>> =
        vec![Box::new(|number| number + 3), Box::new(|number| number * 7 % 1009), Box::new(|number| number ^ 5)];
    let mut sum = 0;
    for number in 0..100000 {
        let mut value = number;
        for step in &steps {
            value = step(value);
        }
        sum += value;
    }
    sum
}

fn front() -> i64 {
    let mut recent = VecDeque::new();
    let mut sum = 0;
    for number in 0..40000 {
        recent.push_front(number);
        if recent.len() > 50 {
            sum += recent.pop_back().unwrap();
        }
    }
    sum
}

fn source(lines: usize) -> String {
    let lines: Vec<String> = (0..lines)
        .map(|line| match line % 5 {
            0 => format!("[section {line}]"),
            1 => format!("; note {line}"),
            2 => format!("  name = value {line}  "),
            3 => String::new(),
            _ => format!("size={line}"),
        })
        .collect();
    lines.join("\n")
}

fn settings() -> i64 {
    let source = source(20000);
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut section = String::new();
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            section = name.to_owned();
            sections.insert(section.clone(), HashMap::new());
            continue;
        }
        let (name, value) = line.split_once('=').unwrap_or(("", line));
        sections.entry(section.clone()).or_default().insert(name.trim().to_owned(), value.trim().to_owned());
    }
    sections.values().map(|values| values.values().map(|value| value.chars().count() as i64).sum::<i64>()).sum()
}

fn longest() -> i64 {
    let source = source(20000);
    let mut words: Vec<&str> = source.split(' ').collect();
    let mut unique: Vec<&str> = words.iter().copied().collect::<HashSet<_>>().into_iter().collect();
    unique.sort();
    words.sort_by_key(|word| std::cmp::Reverse(word.chars().count()));
    words[0].chars().count() as i64 * 100000 + unique.len() as i64
}

fn wrapped() -> i64 {
    let source = source(20000);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in source.split(' ') {
        if line.chars().count() + word.chars().count() + 1 > 60 {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines.push(line);
    lines.len() as i64
}

fn columns() -> i64 {
    let mut sum = 0;
    for row in 0..20000 {
        let cells = [row.to_string(), format!("item {}", row % 100), format!("{:.2}", f64::from(row) / 7.0)];
        sum += format!("{:>6} | {:<12} | {:>10}", cells[0], cells[1], cells[2]).chars().count() as i64;
    }
    sum
}

fn caesar() -> i64 {
    let mut sum = 0;
    for turn in 0..3000 {
        let text = format!("attack at dawn {turn}");
        let shifted: String = text
            .chars()
            .map(|letter| if letter.is_ascii_lowercase() { ((letter as u8 - 97 + 3) % 26 + 97) as char } else { letter })
            .collect();
        sum += shifted.chars().count() as i64 + shifted.find('d').unwrap_or(0) as i64;
    }
    sum
}

fn main() {
    let all: [(&str, fn() -> i64); 28] = [
        ("queue", queue),
        ("grid", grid),
        ("paths", paths),
        ("permutations", permutations),
        ("sets", sets),
        ("accounts", accounts),
        ("counts", counts),
        ("merged", merged),
        ("quick", splitting),
        ("report", report),
        ("reversed", reversed),
        ("titles", titles),
        ("tree", tree),
        ("sorted", sorted),
        ("query", query),
        ("palindromes", palindromes),
        ("flood", flood),
        ("keyed", keyed),
        ("shapes", shapes),
        ("thrown", thrown),
        ("updated", updated),
        ("piped", piped),
        ("front", front),
        ("settings", settings),
        ("longest", longest),
        ("wrapped", wrapped),
        ("columns", columns),
        ("caesar", caesar),
    ];
    let only = std::env::args().nth(1);
    for (name, work) in all {
        if only.as_ref().is_none_or(|only| only == name) {
            let start = Instant::now();
            let result = work();
            println!("{name} {result} {}", start.elapsed().as_nanos() / 1000);
        }
    }
}
