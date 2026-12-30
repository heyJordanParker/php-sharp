use regex::Regex;

fn main() {
    let address = Regex::new(r"([a-z0-9.]+)@([a-z]+)\.(com|org)").expect("a pattern");
    let digits = Regex::new(r"[0-9]+").expect("a pattern");
    let (mut found, mut length) = (0, 0);
    for i in 0..100_000i64 {
        let ending = if i % 3 == 0 { ".net" } else { ".org" };
        let line = format!("order {i} from user.{}@example{ending} at 10:{}", i % 700, i % 60);
        if let Some(groups) = address.captures(&line) {
            found += 1;
            length += groups.get(1).map_or(0, |group| group.as_str().chars().count());
        }
        length += digits.replace_all(&line, "#").chars().count();
    }
    println!("{found} {length}");
}
