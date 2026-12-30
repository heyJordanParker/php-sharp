struct Node {
    children: Option<(Box<Node>, Box<Node>)>,
}

fn build(depth: i64) -> Box<Node> {
    Box::new(Node { children: (depth > 0).then(|| (build(depth - 1), build(depth - 1))) })
}

fn check(node: &Node) -> i64 {
    match &node.children {
        Some((left, right)) => 1 + check(left) + check(right),
        None => 1,
    }
}

fn main() {
    let deepest = 18;
    println!("stretch {}", check(&build(deepest + 1)));
    let kept = build(deepest);
    for depth in (4..=deepest).step_by(4) {
        let turns = 1i64 << (deepest - depth + 4);
        let total: i64 = (0..turns).map(|_| check(&build(depth))).sum();
        println!("{turns} trees of depth {depth} {total}");
    }
    println!("kept {}", check(&kept));
}
