use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::HashMap;

enum Tree {
    Leaf(char),
    Fork(Box<Tree>, Box<Tree>),
}

struct Coder {
    tree: Tree,
    codes: HashMap<char, String>,
}

struct Waiting {
    order: Reverse<(usize, usize)>,
    tree: Tree,
}

impl PartialEq for Waiting {
    fn eq(&self, other: &Self) -> bool {
        self.order == other.order
    }
}

impl Eq for Waiting {}

impl PartialOrd for Waiting {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Waiting {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order.cmp(&other.order)
    }
}

impl Coder {
    fn new(text: &str) -> Self {
        let mut counts: HashMap<char, usize> = HashMap::new();
        let mut order = Vec::new();
        for letter in text.chars() {
            *counts.entry(letter).or_insert_with(|| {
                order.push(letter);
                0
            }) += 1;
        }
        let mut queue = BinaryHeap::new();
        for (made, letter) in order.iter().enumerate() {
            queue.push(Waiting { order: Reverse((counts[letter], made)), tree: Tree::Leaf(*letter) });
        }
        let mut made = counts.len();
        let tree = loop {
            let left = queue.pop().unwrap().tree;
            let Some(right) = queue.pop() else {
                break left;
            };
            let weight = weight(&left, &counts) + weight(&right.tree, &counts);
            let tree = Tree::Fork(Box::new(left), Box::new(right.tree));
            queue.push(Waiting { order: Reverse((weight, made)), tree });
            made += 1;
        };
        let mut codes = HashMap::new();
        name(&tree, String::new(), &mut codes);
        Self { tree, codes }
    }

    fn encode(&self, text: &str) -> String {
        text.chars().map(|letter| self.codes[&letter].as_str()).collect()
    }

    fn decode(&self, bits: &str) -> String {
        let mut text = String::new();
        let mut at = &self.tree;
        for bit in bits.chars() {
            if let Tree::Fork(left, right) = at {
                at = if bit == '0' { left } else { right };
            }
            if let Tree::Leaf(letter) = at {
                text.push(*letter);
                at = &self.tree;
            }
        }
        text
    }
}

fn weight(tree: &Tree, counts: &HashMap<char, usize>) -> usize {
    match tree {
        Tree::Leaf(letter) => counts[letter],
        Tree::Fork(left, right) => weight(left, counts) + weight(right, counts),
    }
}

fn name(tree: &Tree, code: String, codes: &mut HashMap<char, String>) {
    match tree {
        Tree::Leaf(letter) => {
            codes.insert(*letter, code);
        }
        Tree::Fork(left, right) => {
            name(left, format!("{code}0"), codes);
            name(right, format!("{code}1"), codes);
        }
    }
}

fn text(words: usize) -> String {
    let known = ["the", "sea", "holds", "every", "ship", "that", "never", "came", "home", "quickly"];
    let mut text = Vec::new();
    let mut seed = 5;
    for _ in 0..words {
        seed = seed * 16807 % 2147483647;
        text.push(known[seed % 10]);
    }
    text.join(" ")
}

fn main() {
    let text = text(60000);
    let coder = Coder::new(&text);
    let bits = coder.encode(&text);
    let back = coder.decode(&bits);
    println!("{} {} {}", text.len(), bits.len(), back == text);
}
