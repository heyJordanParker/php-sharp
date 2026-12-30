fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#039;"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn main() {
    let mut rows: Vec<String> = Vec::new();
    for i in 0..60000 {
        let name = format!("Item <{}> & \"more\"", i % 100);
        let price = f64::from(i % 5000) / 100.0;
        rows.push(format!(
            "<tr class=\"{}\"><td>{}</td><td>{price:.2}</td></tr>",
            if i % 2 == 0 { "even" } else { "odd" },
            escape(&name)
        ));
    }
    let page = format!("<table>{}</table>", rows.join(""));
    println!("{} {}", page.chars().count(), page.contains("&lt;99&gt;"));
}
