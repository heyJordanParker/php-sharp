use std::collections::HashMap;

fn main() {
    let mut actions: HashMap<&str, Box<dyn Fn(i64, i64) -> i64>> = HashMap::new();
    actions.insert("add", Box::new(|one, two| one + two));
    actions.insert("subtract", Box::new(|one, two| one - two));
    actions.insert("scale", Box::new(|one, two| one * two % 10007));
    actions.insert("least", Box::new(|one, two| one.min(two)));
    actions.insert("mix", Box::new(|one, two| (one * 31 + two) % 65521));
    let names = ["add", "subtract", "scale", "least", "mix"];
    let mut x = 83i64;
    let steps: Vec<(String, i64)> = (0..1000)
        .map(|_| {
            x = x * 48271 % 2147483647;
            (names[(x % 5) as usize].to_string(), x % 97)
        })
        .collect();
    let (mut held, mut missed) = (1, 0);
    for _ in 0..300 {
        for (name, by) in &steps {
            match actions.get(name.as_str()) {
                Some(action) => held = action(held, *by),
                None => missed += 1,
            }
        }
    }
    println!("{held} {missed}");
}
