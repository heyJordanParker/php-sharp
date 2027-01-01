use std::fmt::Write;

struct Item {
    id: i64,
    name: String,
    price: f64,
    tags: Vec<String>,
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn page(items: &[Item]) -> String {
    let mut page = String::from("<ul>\n");
    for item in items {
        write!(page, "<li id=\"item-{}\"><b>{}</b> <i>{}</i>", item.id, escaped(&item.name), item.price).unwrap();
        for tag in &item.tags {
            write!(page, " <span class=\"tag\">{}</span>", escaped(tag)).unwrap();
        }
        page.push_str("</li>\n");
    }
    page.push_str("</ul>\n");
    page
}

fn main() {
    let mut items = Vec::new();
    for id in 0..20000i64 {
        items.push(Item {
            id,
            name: format!("Tea & \"cup\" {id}"),
            price: id as f64 / 4.0,
            tags: vec!["new".to_owned(), format!("<{}>", id % 7), "sale".to_owned()],
        });
    }
    let mut size = 0;
    for _ in 0..20 {
        size += page(&items).chars().count();
    }
    println!("{size}");
}
