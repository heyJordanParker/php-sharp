struct Node {
    key: i64,
    count: i64,
    height: i64,
    left: Option<Box<Node>>,
    right: Option<Box<Node>>,
}

fn height(node: &Option<Box<Node>>) -> i64 {
    node.as_ref().map_or(0, |node| node.height)
}

fn measure(node: &mut Node) {
    node.height = height(&node.left).max(height(&node.right)) + 1;
}

fn turned_right(mut node: Box<Node>) -> Box<Node> {
    let Some(mut top) = node.left.take() else { return node };
    node.left = top.right.take();
    measure(&mut node);
    top.right = Some(node);
    measure(&mut top);
    top
}

fn turned_left(mut node: Box<Node>) -> Box<Node> {
    let Some(mut top) = node.right.take() else { return node };
    node.right = top.left.take();
    measure(&mut node);
    top.left = Some(node);
    measure(&mut top);
    top
}

fn inserted(node: Option<Box<Node>>, key: i64) -> Box<Node> {
    let Some(mut node) = node else {
        return Box::new(Node { key, count: 1, height: 1, left: None, right: None });
    };
    if key == node.key {
        node.count += 1;
        return node;
    }
    if key < node.key {
        node.left = Some(inserted(node.left.take(), key));
    } else {
        node.right = Some(inserted(node.right.take(), key));
    }
    measure(&mut node);
    let lean = height(&node.left) - height(&node.right);
    if lean > 1 {
        if node.left.as_ref().is_some_and(|left| key > left.key) {
            node.left = node.left.take().map(turned_left);
        }
        return turned_right(node);
    }
    if lean < -1 {
        if node.right.as_ref().is_some_and(|right| key < right.key) {
            node.right = node.right.take().map(turned_right);
        }
        return turned_left(node);
    }
    node
}

fn summed(node: &Option<Box<Node>>, depth: i64) -> i64 {
    node.as_ref().map_or(0, |node| {
        summed(&node.left, depth + 1) + node.key % 1000 * depth * node.count + summed(&node.right, depth + 1)
    })
}

fn main() {
    let mut root = None;
    let mut x = 5i64;
    for _ in 0..60000 {
        x = x * 48271 % 2147483647;
        root = Some(inserted(root, x % 100000));
    }
    println!("{} {}", height(&root), summed(&root, 1));
}
