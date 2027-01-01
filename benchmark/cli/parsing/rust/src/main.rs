enum Node {
    Number(i64),
    Nodes(Vec<Node>),
}

impl Node {
    fn summed(&self, depth: i64) -> i64 {
        match self {
            Node::Number(held) => held * depth,
            Node::Nodes(nodes) => nodes.iter().map(|node| node.summed(depth + 1)).sum(),
        }
    }

    fn count(&self) -> i64 {
        match self {
            Node::Number(_) => 1,
            Node::Nodes(nodes) => 1 + nodes.iter().map(Node::count).sum::<i64>(),
        }
    }

    fn shown(&self) -> String {
        match self {
            Node::Number(held) => held.to_string(),
            Node::Nodes(nodes) => format!("[{}]", nodes.iter().map(Node::shown).collect::<Vec<_>>().join(",")),
        }
    }
}

struct Parser<'text> {
    text: &'text [u8],
    at: usize,
}

impl Parser<'_> {
    fn parsed(&mut self) -> Node {
        if self.text[self.at] != b'[' {
            let mut held = 0;
            while self.at < self.text.len() && self.text[self.at].is_ascii_digit() {
                held = held * 10 + i64::from(self.text[self.at] - b'0');
                self.at += 1;
            }
            return Node::Number(held);
        }
        let mut nodes = Vec::new();
        while self.text[self.at] != b']' {
            self.at += 1;
            nodes.push(self.parsed());
        }
        self.at += 1;
        Node::Nodes(nodes)
    }
}

fn made(seed: i64, depth: i64) -> String {
    let next = seed * 48271 % 2147483647;
    if depth == 0 || next % 7 == 0 {
        return (next % 1000).to_string();
    }
    let parts: Vec<String> = (0..next % 4 + 1).map(|i| made(next + i, depth - 1)).collect();
    format!("[{}]", parts.join(","))
}

fn main() {
    let text = made(17, 9);
    let mut sum = 0;
    for turn in 0..30 {
        let node = Parser { text: text.as_bytes(), at: 0 }.parsed();
        sum = (sum + node.summed(1)) % 1000003;
        if turn == 29 {
            println!("{} {}", node.shown() == text, node.count());
        }
    }
    println!("{} {sum}", text.len());
}
