use std::collections::HashMap;

fn read(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut name = "main";
    for line in text.lines() {
        let plain = line.trim();
        if plain.is_empty() || plain.starts_with('#') {
            continue;
        }
        if plain.starts_with('[') {
            name = &plain[1..plain.len() - 1];
            continue;
        }
        if let Some((key, value)) = plain.split_once('=') {
            sections
                .entry(name.to_string())
                .or_default()
                .insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    sections
}

fn main() {
    let mut lines: Vec<String> = ["# the settings", "debug = true", ""].map(String::from).to_vec();
    for at in 0..20 {
        lines.push(format!("[part{at}]"));
        for key in 0..8 {
            lines.push(format!("  key{key} = value {}", at * key));
        }
    }
    let text = lines.join("\n");
    let mut sum = 0;
    for round in 0..60 {
        for (name, section) in read(&text) {
            sum += name.len() * section.len();
            sum += section.get(&format!("key{}", round % 8)).map_or(4, |value| value.len());
        }
    }
    println!("{sum}");
}
