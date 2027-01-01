struct Branch {
    value: i64,
    left: Option<Box<Branch>>,
    right: Option<Box<Branch>>,
}

fn visited<'tree>(branch: &'tree Option<Box<Branch>>) -> Box<dyn Iterator<Item = i64> + 'tree> {
    match branch {
        None => Box::new(std::iter::empty()),
        Some(branch) => {
            Box::new(visited(&branch.left).chain(std::iter::once(branch.value)).chain(visited(&branch.right)))
        }
    }
}

fn grown(low: i64, high: i64) -> Option<Box<Branch>> {
    if low > high {
        return None;
    }
    let value = (low + high) / 2;
    Some(Box::new(Branch { value, left: grown(low, value - 1), right: grown(value + 1, high) }))
}

fn main() {
    let root = grown(1, 500);
    let mut sum = 0;
    for _ in 0..60 {
        for value in visited(&root) {
            sum = (sum * 3 + value) % 1000003;
        }
    }
    println!("{sum}");
}
