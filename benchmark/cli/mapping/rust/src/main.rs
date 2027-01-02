use std::collections::HashMap;

fn are_alike(one: &str, two: &str) -> bool {
    if one.chars().count() != two.chars().count() {
        return false;
    }
    let (mut there, mut back) = (HashMap::new(), HashMap::new());
    for (first, second) in one.chars().zip(two.chars()) {
        match (there.get(&first), back.get(&second)) {
            (None, None) => {
                there.insert(first, second);
                back.insert(second, first);
            }
            (Some(known), Some(from)) if *known == second && *from == first => {}
            _ => return false,
        }
    }
    true
}

fn main() {
    let words: Vec<&str> =
        "paper title egg add foo bar badc baba turret hollow noon deed level civic radar kayak".split(' ').collect();
    let mut alike = 0;
    for round in 0..60 {
        for one in &words {
            for two in &words {
                if are_alike(one, two) {
                    alike += round % 3 + 1;
                }
            }
        }
    }
    println!("{alike}");
}
