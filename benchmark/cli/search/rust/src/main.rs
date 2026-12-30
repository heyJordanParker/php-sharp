struct Branch {
    key: i64,
    value: i64,
    left: Option<Box<Branch>>,
    right: Option<Box<Branch>>,
}

#[derive(Default)]
struct Search {
    root: Option<Box<Branch>>,
    size: i64,
}

impl Search {
    fn put(&mut self, key: i64, value: i64) {
        let mut at = &mut self.root;
        while let Some(branch) = at {
            if key == branch.key {
                branch.value = value;
                return;
            }
            at = if key < branch.key { &mut branch.left } else { &mut branch.right };
        }
        *at = Some(Box::new(Branch { key, value, left: None, right: None }));
        self.size += 1;
    }

    fn get(&self, key: i64) -> Option<i64> {
        let mut at = &self.root;
        while let Some(branch) = at {
            if key == branch.key {
                return Some(branch.value);
            }
            at = if key < branch.key { &branch.left } else { &branch.right };
        }
        None
    }
}

fn main() {
    let mut search = Search::default();
    let mut seed: i64 = 5;
    for index in 0..200000 {
        seed = seed * 16807 % 2147483647;
        search.put(seed % 300000, index);
    }
    let mut total = 0;
    for key in 0..300000 {
        total += search.get(key).unwrap_or(1);
    }
    println!("{} {}", search.size, total);
}
