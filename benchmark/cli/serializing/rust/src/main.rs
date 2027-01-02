struct Record {
    id: i64,
    title: String,
    is_done: bool,
    tags: Vec<String>,
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn written(record: &Record) -> String {
    let tags: Vec<String> = record.tags.iter().map(|tag| quoted(tag)).collect();
    format!(
        "{{\"id\":{},\"title\":{},\"done\":{},\"tags\":[{}]}}",
        record.id,
        quoted(&record.title),
        record.is_done,
        tags.join(",")
    )
}

fn main() {
    let mut records = Vec::new();
    for at in 0..800 {
        let tags: &[&str] = match at % 3 {
            0 => &["new", "small \"one\""],
            1 => &["old"],
            _ => &[],
        };
        records.push(Record {
            id: at,
            title: format!("task \"{at}\" of many"),
            is_done: at % 2 == 0,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
        });
    }
    let mut length = 0;
    let mut last = String::new();
    for _ in 0..8 {
        last = format!("[{}]", records.iter().map(written).collect::<Vec<_>>().join(","));
        length += last.chars().count();
    }
    println!("{length} {}", &last[..60]);
}
