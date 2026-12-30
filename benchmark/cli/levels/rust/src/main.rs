struct Node {
    name: String,
    size: usize,
    children: Vec<Node>,
}

impl Node {
    fn total(&self) -> usize {
        self.size + self.children.iter().map(Node::total).sum::<usize>()
    }

    fn path(&self, start: &str) -> String {
        let mut longest = format!("{start}/{}", self.name);
        for child in &self.children {
            let found = child.path(&format!("{start}/{}", self.name));
            if found.chars().count() > longest.chars().count() {
                longest = found;
            }
        }
        longest
    }
}

fn main() {
    let mut nodes: Vec<(String, usize)> = vec![("root".to_string(), 1)];
    let (mut made, mut count) = (1, 1);
    for _ in 0..7 {
        count *= 5;
        for _ in 0..count {
            nodes.push((format!("n{made}"), made % 97));
            made += 1;
        }
    }
    let mut built: Vec<Option<Node>> =
        nodes.into_iter().map(|(name, size)| Some(Node { name, size, children: Vec::new() })).collect();
    for i in (1..built.len()).rev() {
        let node = built[i].take().unwrap();
        built[(i - 1) / 5].as_mut().unwrap().children.insert(0, node);
    }
    let root = built[0].take().unwrap();
    println!("{made} {} {}", root.total(), root.path("").chars().count());
}
