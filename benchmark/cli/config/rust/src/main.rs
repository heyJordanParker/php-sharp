use std::collections::HashMap;
use std::fmt;

enum Setting {
    Text(String),
    Number(i64),
    Flag(bool),
    Many(Vec<Setting>),
}

impl fmt::Display for Setting {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(to, "\"{text}\""),
            Self::Number(number) => write!(to, "{number}"),
            Self::Flag(is_on) => write!(to, "{is_on}"),
            Self::Many(values) => {
                let values: Vec<String> = values.iter().map(ToString::to_string).collect();
                write!(to, "[{}]", values.join(", "))
            }
        }
    }
}

struct Section {
    #[expect(dead_code)]
    name: String,
    settings: HashMap<String, Setting>,
}

struct Problem {
    line: usize,
    reason: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "line {}: {}", self.line, self.reason)
    }
}

fn read(source: &str) -> Result<Vec<Section>, Problem> {
    let mut sections: Vec<Section> = Vec::new();
    for (index, line) in source.split('\n').enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            sections.push(Section { name: name.to_owned(), settings: HashMap::new() });
            continue;
        }
        let problem = |reason: &str| Problem { line: index + 1, reason: reason.to_owned() };
        let (key, value) = line.split_once('=').ok_or_else(|| problem("a setting needs a value"))?;
        let section = sections.last_mut().ok_or_else(|| problem("a setting needs a section"))?;
        section.settings.insert(key.trim().to_owned(), setting(value.trim(), index + 1)?);
    }
    Ok(sections)
}

fn setting(text: &str, line: usize) -> Result<Setting, Problem> {
    if text.len() > 1
        && let Some(text) = text.strip_prefix('"').and_then(|text| text.strip_suffix('"'))
    {
        return Ok(Setting::Text(text.to_owned()));
    }
    if let Some(values) = text.strip_prefix('[').and_then(|text| text.strip_suffix(']')) {
        return Ok(Setting::Many(values.split(',').map(|part| setting(part.trim(), line)).collect::<Result<_, _>>()?));
    }
    match text {
        "true" => return Ok(Setting::Flag(true)),
        "false" => return Ok(Setting::Flag(false)),
        _ => {}
    }
    text.parse().map(Setting::Number).map_err(|_| Problem { line, reason: format!("{text} is no value") })
}

fn source(sections: i64) -> String {
    let mut text = "# settings\n".to_owned();
    for section in 0..sections {
        text += &format!("\n[server.{section}]\n");
        for port in 0..4 {
            text += &format!("port_{port} = {}\n", 8000 + port * section);
        }
        text += &format!("name = \"server {section}\"\nactive = {}\n", section % 3 == 0);
        text += &format!("hosts = [\"a{section}.test\", \"b{section}.test\", {section}]\n");
    }
    text
}

fn main() {
    let source = source(20000);
    match read(&source) {
        Ok(sections) => {
            let (mut count, mut length) = (0, 0);
            for section in &sections {
                for (key, setting) in &section.settings {
                    count += 1;
                    length += key.len() + setting.to_string().len();
                }
            }
            println!("{} {count} {length}", sections.len());
        }
        Err(problem) => println!("{problem}"),
    }
    match read(&(source + "[last]\nbroken = maybe\n")) {
        Ok(_) => println!("read"),
        Err(problem) => println!("{problem}"),
    }
}
