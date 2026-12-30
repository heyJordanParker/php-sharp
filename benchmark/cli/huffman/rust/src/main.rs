use std::collections::HashMap;

struct Node {
    weight: i64,
    letter: Option<char>,
    children: Option<(Box<Node>, Box<Node>)>,
}

fn named(node: &Node, code: &str, codes: &mut HashMap<char, String>) {
    match &node.children {
        Some((left, right)) => {
            named(left, &format!("{code}0"), codes);
            named(right, &format!("{code}1"), codes);
        }
        None => {
            codes.insert(node.letter.unwrap(), code.to_owned());
        }
    }
}

fn main() {
    let from: Vec<char> = "abcdefghijklmnopqrstuvwxyz    eeeettaao".chars().collect();
    let mut text = String::new();
    let mut x = 5usize;
    for _ in 0..60000 {
        x = x * 48271 % 2147483647;
        text.push(from[x % 39]);
    }
    let mut counts: Vec<(char, i64)> = Vec::new();
    let mut places: HashMap<char, usize> = HashMap::new();
    for letter in text.chars() {
        let place = *places.entry(letter).or_insert_with(|| {
            counts.push((letter, 0));
            counts.len() - 1
        });
        counts[place].1 += 1;
    }
    let mut nodes: Vec<Node> =
        counts.iter().map(|&(letter, weight)| Node { weight, letter: Some(letter), children: None }).collect();
    while nodes.len() > 1 {
        nodes.sort_by_key(|node| -node.weight * 1000 - i64::from(node.letter.is_some()));
        let one = nodes.pop().unwrap();
        let two = nodes.pop().unwrap();
        nodes.push(Node {
            weight: one.weight + two.weight,
            letter: None,
            children: Some((Box::new(one), Box::new(two))),
        });
    }
    let mut codes = HashMap::new();
    named(&nodes[0], "", &mut codes);
    let (mut bits, mut ones) = (0, 0);
    for letter in text.chars() {
        let code = &codes[&letter];
        bits += code.len();
        ones += i64::from(code.starts_with('1'));
    }
    println!("{bits} {ones} {}", codes.len());
}
