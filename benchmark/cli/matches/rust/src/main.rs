use std::collections::BTreeMap;

fn main() {
    let mut names = Vec::new();
    let mut x = 21i64;
    for _ in 0..400 {
        let mut name = String::new();
        for _ in 0..4 {
            x = x * 48271 % 2147483647;
            name.push_str(["ka", "lo", "mi", "ren", "tu", "sa", "vo"][x as usize % 7]);
        }
        names.push(name);
    }
    let mut near = 0;
    for i in 0..names.len() {
        for j in i + 1..names.len() {
            if names[i].starts_with("ka") && names[j].ends_with("lo") || names[i] == names[j] {
                near += 1;
            }
            if names[i].contains(&names[j][0..4]) {
                near += 2;
            }
        }
    }
    let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
    for name in &names {
        *groups.entry(&name[0..2]).or_insert(0) += 1;
    }
    let shown: Vec<String> = groups.iter().map(|(name, count)| format!("{name}{count}")).collect();
    println!("{near} {}", shown.join(","));
}
