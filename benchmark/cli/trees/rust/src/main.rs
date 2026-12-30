struct Node {
    left: Option<Box<Node>>,
    right: Option<Box<Node>>,
}

impl Node {
    fn of_depth(depth: i64) -> Box<Node> {
        if depth == 0 {
            Box::new(Node { left: None, right: None })
        } else {
            Box::new(Node { left: Some(Node::of_depth(depth - 1)), right: Some(Node::of_depth(depth - 1)) })
        }
    }

    fn count(&self) -> i64 {
        1 + self.left.as_ref().map_or(0, |left| left.count()) + self.right.as_ref().map_or(0, |right| right.count())
    }
}

fn main() {
    let deepest = 18;
    let kept = Node::of_depth(deepest);
    let mut depth = 4;
    while depth <= deepest {
        let trees = 1i64 << (deepest - depth + 4);
        let mut nodes = 0;
        for _ in 0..trees {
            nodes += Node::of_depth(depth).count();
        }
        println!("{trees} trees of depth {depth} hold {nodes}");
        depth += 4;
    }
    println!("kept {}", kept.count());
}
