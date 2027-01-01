struct Page {
    html: String,
    links: usize,
}

struct Renderer<'a> {
    lines: Vec<&'a str>,
    html: String,
    links: usize,
    at: usize,
}

impl<'a> Renderer<'a> {
    fn new(source: &'a str) -> Self {
        Self { lines: source.split('\n').collect(), html: String::new(), links: 0, at: 0 }
    }

    fn render(mut self) -> Page {
        while self.at < self.lines.len() {
            let line = self.lines[self.at];
            if line.is_empty() {
                self.at += 1;
            } else if line.starts_with('#') {
                self.heading(line);
            } else if line.starts_with("- ") {
                self.items();
            } else if line.starts_with("```") {
                self.code();
            } else {
                self.paragraph();
            }
        }
        Page { html: self.html, links: self.links }
    }

    fn heading(&mut self, line: &str) {
        let text = line.trim_start_matches('#');
        let level = line.len() - text.len();
        let inner = self.inline(text.trim());
        self.html.push_str(&format!("<h{level}>{inner}</h{level}>\n"));
        self.at += 1;
    }

    fn items(&mut self) {
        self.html.push_str("<ul>\n");
        while self.at < self.lines.len() && self.lines[self.at].starts_with("- ") {
            let inner = self.inline(&self.lines[self.at][2..]);
            self.html.push_str(&format!("<li>{inner}</li>\n"));
            self.at += 1;
        }
        self.html.push_str("</ul>\n");
    }

    fn code(&mut self) {
        let mut held = Vec::new();
        self.at += 1;
        while self.at < self.lines.len() && self.lines[self.at] != "```" {
            held.push(escaped(self.lines[self.at]));
            self.at += 1;
        }
        self.at += 1;
        self.html.push_str(&format!("<pre><code>{}</code></pre>\n", held.join("\n")));
    }

    fn paragraph(&mut self) {
        let mut held = Vec::new();
        while self.at < self.lines.len() && !self.lines[self.at].is_empty() {
            held.push(self.inline(self.lines[self.at]));
            self.at += 1;
        }
        self.html.push_str(&format!("<p>{}</p>\n", held.join(" ")));
    }

    fn inline(&mut self, text: &str) -> String {
        let mut written = String::new();
        let mut index = 0;
        while let Some(letter) = text[index..].chars().next() {
            if letter == '*' {
                let mark = if text[index..].starts_with("**") { "**" } else { "*" };
                let start = index + mark.len();
                if let Some(end) = text[start..].find(mark).map(|end| end + start) {
                    let tag = if mark.len() == 2 { "strong" } else { "em" };
                    let inner = self.inline(&text[start..end]);
                    written.push_str(&format!("<{tag}>{inner}</{tag}>"));
                    index = end + mark.len();
                    continue;
                }
            }
            if letter == '`'
                && let Some(end) = text[index + 1..].find('`').map(|end| end + index + 1)
            {
                written.push_str(&format!("<code>{}</code>", escaped(&text[index + 1..end])));
                index = end + 1;
                continue;
            }
            if letter == '['
                && let Some(middle) = text[index..].find("](").map(|middle| middle + index)
                && let Some(end) = text[middle..].find(')').map(|end| end + middle)
            {
                self.links += 1;
                let inner = self.inline(&text[index + 1..middle]);
                written.push_str(&format!("<a href=\"{}\">{inner}</a>", escaped(&text[middle + 2..end])));
                index = end + 1;
                continue;
            }
            escape(letter, &mut written);
            index += letter.len_utf8();
        }
        written
    }
}

fn escaped(text: &str) -> String {
    let mut written = String::new();
    for letter in text.chars() {
        escape(letter, &mut written);
    }
    written
}

fn escape(letter: char, written: &mut String) {
    match letter {
        '&' => written.push_str("&amp;"),
        '<' => written.push_str("&lt;"),
        '>' => written.push_str("&gt;"),
        '"' => written.push_str("&quot;"),
        letter => written.push(letter),
    }
}

fn document(sections: usize) -> String {
    let words = [
        "the",
        "release",
        "keeps *every* order",
        "a **bold** claim",
        "`read()` & `write()`",
        "see [the guide](https://shop.test/guide?a=1&b=2)",
        "1 < 2",
        "customers",
        "and",
        "\"quoted\" text",
        "with",
        "few parts",
    ];
    let mut lines = Vec::new();
    let mut seed = 11usize;
    for section in 1..=sections {
        lines.push(format!("{} Section {section}", "#".repeat(section % 3 + 1)));
        lines.push(String::new());
        for _ in 0..3 {
            let mut parts = Vec::new();
            for _ in 0..9 {
                seed = seed * 48271 % 2147483647;
                parts.push(words[seed % words.len()]);
            }
            lines.push(parts.join(" "));
        }
        lines.push(String::new());
        for item in 0..4 {
            seed = seed * 48271 % 2147483647;
            lines.push(format!("- item {item} has {}", words[seed % words.len()]));
        }
        lines.push(String::new());
        lines.push("```".to_owned());
        lines.push(format!("if (a < {section} && b > 2) {{ return \"x\"; }}"));
        lines.push("```".to_owned());
        lines.push(String::new());
    }
    lines.join("\n")
}

fn main() {
    let source = document(4000);
    let page = Renderer::new(&source).render();
    let headings = page.html.split('\n').filter(|line| line.starts_with("<h2")).count();
    println!("{} {} {headings} {}", source.len(), page.html.len(), page.links);
    println!("{}", page.html.split('\n').take(24).collect::<Vec<_>>().join("\n"));
}
