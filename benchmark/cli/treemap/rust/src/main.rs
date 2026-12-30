struct Node {
    key: i64,
    value: i64,
    left: Option<Box<Node>>,
    right: Option<Box<Node>>,
}

fn put(root: &mut Node, key: i64, value: i64) {
    let mut at = root;
    while at.key != key {
        let next = if key < at.key { &mut at.left } else { &mut at.right };
        at = next.get_or_insert_with(|| Box::new(Node { key, value, left: None, right: None }));
    }
    at.value = value;
}

fn read(root: &Node, key: i64) -> i64 {
    let mut at = Some(root);
    while let Some(node) = at {
        if node.key == key {
            return node.value;
        }
        at = if key < node.key { node.left.as_deref() } else { node.right.as_deref() };
    }
    0
}

fn depth(node: Option<&Node>) -> i64 {
    node.map_or(0, |node| depth(node.left.as_deref()).max(depth(node.right.as_deref())) + 1)
}

fn summed(node: Option<&Node>, sum: i64) -> i64 {
    let Some(node) = node else { return sum };
    let left = summed(node.left.as_deref(), sum);
    summed(node.right.as_deref(), (left * 31 + node.key + node.value) % 1000000007)
}

fn main() {
    let mut root = Node { key: 1000000, value: 0, left: None, right: None };
    let mut x = 19i64;
    for i in 0..30000 {
        x = x * 48271 % 2147483647;
        put(&mut root, x % 2000000, i);
    }
    let mut found = 0;
    for _ in 0..60000 {
        x = x * 48271 % 2147483647;
        found += read(&root, x % 2000000);
    }
    println!("{found} {} {}", depth(Some(&root)), summed(Some(&root), 0));
}
