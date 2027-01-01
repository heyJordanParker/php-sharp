use std::collections::HashMap;

fn filled(template: &str, values: &HashMap<&str, String>) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some(open) = template[at..].find('{').map(|found| found + at) {
        let close = template[open..].find('}').map_or(open, |found| found + open);
        out.push_str(&template[at..open]);
        out.push_str(values.get(&template[open + 1..close]).map_or("?", String::as_str));
        at = close + 1;
    }
    out.push_str(&template[at..]);
    out
}

fn main() {
    let template = "Dear {name}, your order {order} of {count} {thing} ships on {day}. {missing} Regards, {shop}";
    let mut length = 0;
    let mut last = String::new();
    for i in 0..20000usize {
        let mut values: HashMap<&str, String> = HashMap::new();
        values.insert("name", ["Ada", "Grace", "Edsger"][i % 3].to_string());
        values.insert("order", (i * 7).to_string());
        values.insert("count", (i % 9 + 1).to_string());
        values.insert("thing", ["lamps", "chairs"][i % 2].to_string());
        values.insert("day", ["Monday", "Tuesday", "Friday"][i / 3 % 3].to_string());
        values.insert("shop", "The Shop".to_string());
        last = filled(template, &values);
        length += last.len();
    }
    println!("{length} {last}");
}
