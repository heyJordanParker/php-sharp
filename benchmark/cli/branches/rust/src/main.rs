struct Leaf {
    key: i64,
    left: Option<Box<Leaf>>,
    right: Option<Box<Leaf>>,
}

fn insert(root: &mut Option<Box<Leaf>>, key: i64) {
    let mut at = root;
    while let Some(leaf) = at {
        if leaf.key == key {
            return;
        }
        at = if key < leaf.key { &mut leaf.left } else { &mut leaf.right };
    }
    *at = Some(Box::new(Leaf { key, left: None, right: None }));
}

fn has(root: &Option<Box<Leaf>>, key: i64) -> bool {
    let mut at = root;
    while let Some(leaf) = at {
        if leaf.key == key {
            return true;
        }
        at = if key < leaf.key { &leaf.left } else { &leaf.right };
    }
    false
}

fn depth(leaf: &Option<Box<Leaf>>) -> usize {
    leaf.as_ref().map_or(0, |leaf| 1 + depth(&leaf.left).max(depth(&leaf.right)))
}

fn main() {
    let mut root = None;
    let mut x = 1i64;
    for _ in 0..100000 {
        x = x * 48271 % 2147483647;
        insert(&mut root, x % 1000000);
    }
    let mut found = 0;
    for _ in 0..300000 {
        x = x * 48271 % 2147483647;
        if has(&root, x % 1000000) {
            found += 1;
        }
    }
    println!("{found} {}", depth(&root));
}
