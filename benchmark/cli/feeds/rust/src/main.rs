struct Entry {
    number: usize,
    title: String,
    tags: Vec<String>,
    read: bool,
}

struct Feed {
    seed: usize,
    number: usize,
    count: usize,
}

impl Feed {
    fn drawn(&mut self, most: usize) -> usize {
        self.seed = self.seed * 16807 % 2147483647;
        self.seed / 16 % most
    }
}

const WORDS: [&str; 9] = ["Release", "Notes", "Weekly", "Garden", "Rust", "Tea", "Till", "Order", "Night"];

impl Iterator for Feed {
    type Item = Entry;

    fn next(&mut self) -> Option<Entry> {
        if self.number == self.count {
            return None;
        }
        self.number += 1;
        let tags = (0..self.drawn(4)).map(|_| WORDS[self.drawn(9)].to_lowercase()).collect();
        let title = format!("{} & {} <{}>", WORDS[self.drawn(9)], WORDS[self.drawn(9)], self.number);
        Some(Entry { number: self.number, title, tags, read: self.drawn(3) == 0 })
    }
}

struct Pages<I> {
    entries: I,
    size: usize,
}

impl<I: Iterator<Item = Entry>> Iterator for Pages<I> {
    type Item = Vec<Entry>;

    fn next(&mut self) -> Option<Vec<Entry>> {
        let page: Vec<Entry> = self.entries.by_ref().take(self.size).collect();
        (!page.is_empty()).then_some(page)
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn shown(entry: &Entry) -> String {
    let mut tags: Vec<&String> = Vec::new();
    for tag in &entry.tags {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let tags: String = tags.iter().map(|tag| format!("<li>{tag}</li>")).collect();
    format!("<article id=\"{}\"><h2>{}</h2><ul>{tags}</ul></article>", entry.number, escaped(&entry.title))
}

fn main() {
    let feed = Feed { seed: 3, number: 0, count: 40000 };
    let (mut pages, mut letters, mut first) = (0, 0, String::new());
    for page in (Pages { entries: feed.filter(|entry| !entry.read), size: 25 }) {
        let html = page.iter().map(shown).collect::<Vec<_>>().join("\n");
        if pages == 0 {
            first = html.split('\n').next().unwrap().to_owned();
        }
        pages += 1;
        letters += html.chars().count();
    }
    println!("{first}");
    println!("{pages} pages, {letters} letters");
}
