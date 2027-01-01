//! The classes whose methods a page calls on the server: each that implements `Sharp.Web.Remote`.
//!
//! On the server the class gains the method that answers a call by its name. In the browser it is another class of the
//! same name, whose methods send the call. Both are written from the class's own source, so a call and its answer have
//! the types the method declares.

use crate::markup::Lowered;
use crate::markup::Segment;
use crate::markup::Side;

type Range = (usize, usize);

/// A method a page calls: its name, what it gives, and each parameter's type and name.
struct Method {
    /// Who may call it, `public` or `internal`, and its other modifiers.
    access: Range,
    gives: Range,
    name: Range,
    parameters: Vec<(Range, Range)>,
    /// The whole list of parameters.
    list: Range,
}

struct Class {
    name: Range,
    /// Where the class's heritage starts, and where its body opens and closes.
    heritage: usize,
    body: Range,
    methods: Vec<Method>,
}

/// The source with each comment and each text as spaces, so a search finds code alone.
fn code(source: &[u8]) -> Vec<u8> {
    let mut code = source.to_vec();
    let mut at = 0;
    while at < source.len() {
        let end = match &source[at..] {
            [b'/', b'/', ..] => source[at..].iter().position(|&byte| byte == b'\n').map(|end| at + end),
            [b'/', b'*', ..] => source[at + 2..].windows(2).position(|pair| pair == b"*/").map(|end| at + end + 4),
            [quote @ (b'"' | b'`'), ..] => {
                let mut end = at + 1;
                while end < source.len() && source[end] != *quote {
                    end += if source[end] == b'\\' { 2 } else { 1 };
                }

                Some(end + 1)
            }
            _ => {
                at += 1;
                continue;
            }
        };
        let end = end.unwrap_or(source.len()).min(source.len());
        code[at..end].iter_mut().filter(|byte| **byte != b'\n').for_each(|byte| *byte = b' ');
        at = end;
    }

    code
}

fn is_name_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The place of the word in the code from `from` on.
fn word(code: &[u8], from: usize, word: &[u8]) -> Option<usize> {
    let mut at = from;
    while let Some(found) = code.get(at..)?.windows(word.len()).position(|window| window == word) {
        let start = at + found;
        let alone = |byte: Option<&u8>| !byte.is_some_and(|&byte| is_name_part(byte));
        if alone(start.checked_sub(1).and_then(|before| code.get(before))) && alone(code.get(start + word.len())) {
            return Some(start);
        }
        at = start + word.len();
    }

    None
}

/// The place of the bracket that closes the one at `open`.
fn closing(code: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, byte) in code.iter().enumerate().skip(open) {
        match byte {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if at > 0 && code[at - 1] == b'=' => {}
            b')' | b']' | b'}' | b'>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }

    None
}

/// As [`closing`] for a body, whose `<` may compare.
fn body_end(code: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, byte) in code.iter().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }

    None
}

fn trimmed(code: &[u8], (mut start, mut end): Range) -> Range {
    while start < end && code[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && code[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    (start, end)
}

/// Splits a type and the name after it.
fn typed(code: &[u8], range: Range) -> Option<(Range, Range)> {
    let (start, end) = trimmed(code, range);
    let name = (start..end).rev().take_while(|&at| is_name_part(code[at])).last()?;

    (name > start).then(|| (trimmed(code, (start, name)), (name, end)))
}

fn class_of(code: &[u8]) -> Option<Class> {
    let keyword = word(code, 0, b"class")?;
    let (name, _) = trimmed(code, (keyword + b"class".len(), code.len()));
    let name_end = name + code[name..].iter().take_while(|&&byte| is_name_part(byte)).count();
    let open = name_end + code[name_end..].iter().position(|&byte| byte == b'{')?;
    word(&code[..open], name_end, b"Remote")?;
    let close = body_end(code, open)?;
    let mut methods = Vec::new();
    let mut from = open;
    let open_to_pages = |from| {
        let each = [b"public".as_slice(), b"internal"].map(|access| word(&code[..close], from, access));

        each.into_iter().flatten().min()
    };
    while let Some(at) = open_to_pages(from) {
        from = at + b"public".len();
        let Some(list) = code[at..close].iter().position(|&byte| byte == b'(').map(|found| at + found) else { break };
        // A field or a property ends before the next list.
        let between = code[at..list].iter().any(|byte| matches!(byte, b';' | b'{' | b'}' | b'='));
        let Some(asynchronous) = word(&code[..list], at, b"async").filter(|_| !between) else { continue };
        let Some((gives, name)) = typed(code, (asynchronous + b"async".len(), list)) else { continue };
        let Some(end) = closing(code, list) else { break };
        let mut parameters = Vec::new();
        let (mut start, mut depth) = (list + 1, 0usize);
        for place in list + 1..=end {
            match code[place] {
                b'<' | b'(' | b'[' | b'{' => depth += 1,
                b'>' | b']' | b'}' => depth = depth.saturating_sub(1),
                b',' | b')' if depth == 0 => {
                    let given = (start, place);
                    let value = code[start..place].iter().position(|&byte| byte == b'=').map(|found| start + found);
                    parameters.extend(typed(code, value.map_or(given, |value| (start, value))));
                    start = place + 1;
                }
                b')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let access = trimmed(code, (at, asynchronous));
        methods.push(Method { access, gives, name, parameters, list: (list + 1, end) });
        from = end;
    }

    Some(Class { name: (name, name_end), heritage: name_end, body: (open, close), methods })
}

/// Whether the source declares a class a page calls on the server.
#[must_use]
pub fn is_remote(source: &[u8]) -> bool {
    source.windows(b"Remote".len()).any(|window| window == b"Remote") && class_of(&code(source)).is_some()
}

struct Writer<'source> {
    source: &'source [u8],
    text: Vec<u8>,
    segments: Vec<Segment>,
}

impl Writer<'_> {
    fn write(&mut self, anchor: usize, text: &str) {
        self.segment(anchor, text.len(), false);
        self.text.extend_from_slice(text.as_bytes());
    }

    fn copy(&mut self, (start, end): Range) {
        self.segment(start, end - start, true);
        self.text.extend_from_slice(&self.source[start..end]);
    }

    fn segment(&mut self, source: usize, length: usize, copied: bool) {
        if length > 0 {
            self.segments.push(Segment::new(self.text.len(), source, length, copied));
        }
    }

    fn text_of(&self, (start, end): Range) -> String {
        String::from_utf8_lossy(&self.source[start..end]).into_owned()
    }
}

/// Writes the class as `side` has it: the one that answers a call, or the one that sends it.
#[must_use]
pub fn lower_remote(source: &[u8], side: Side) -> Option<Lowered> {
    let code = code(source);
    let class = class_of(&code)?;
    let namespace = word(&code, 0, b"namespace").map(|at| {
        let end = at + code[at..].iter().position(|&byte| byte == b';').unwrap_or(0);

        (trimmed(&code, (at + b"namespace".len(), end)), end + 1)
    });
    let mut writer = Writer { source, text: Vec::new(), segments: Vec::new() };
    let after = namespace.map_or(0, |(_, end)| end);
    writer.copy((0, after));
    writer.write(after, "\n\nimport Sharp.Web.RemoteCall;\n");
    match side {
        Side::Server => {
            writer.copy((after, class.body.1));
            let at = class.name.0;
            writer.write(at, "\n    public async string? sharpAnswer(string sharpMethod, string sharpGiven)\n    {\n");
            for method in &class.methods {
                let name = writer.text_of(method.name);
                writer.write(at, &format!("        if (RemoteCall.names(sharpMethod, \"{name}\")) {{\n            "));
                let nothing = &source[method.gives.0..method.gives.1] == b"void";
                writer.write(at, if nothing { "await this." } else { "return RemoteCall.answer(await this." });
                writer.write(method.name.0, &format!("{name}("));
                for (place, (kind, _)) in method.parameters.iter().enumerate() {
                    let kind = writer.text_of(*kind);
                    writer.write(at, &format!("RemoteCall.given<{kind}>(sharpGiven, {place}), "));
                }
                let end = if nothing { ");\n\n            return \"null\";\n        }\n" } else { "));\n        }\n" };
                writer.write(at, end);
            }
            writer.write(at, "\n        return null;\n    }\n");
            writer.write(at, "\n    public void sharpServed()\n    {\n        RemoteCall.serve(this);\n    }\n");
            writer.copy((class.body.1, source.len()));
        }
        Side::Browser => {
            // The page holds the types of the calls alone, so it imports nothing that only the server's code names.
            let types = class.methods.iter().flat_map(|method| [method.gives, method.list]);
            let types: Vec<&[u8]> = types.map(|(start, end)| &code[start..end]).collect();
            let mut from = after;
            while let Some(start) = word(&code[..class.name.0], from, b"import") {
                let Some(end) = code[start..].iter().position(|&byte| byte == b';').map(|end| start + end) else {
                    break;
                };
                let (_, last) = trimmed(&code, (start, end));
                let name = (start..last).rev().take_while(|&at| is_name_part(code[at])).last().unwrap_or(last);
                writer.copy((from, start));
                if types.iter().any(|types| word(types, 0, &code[name..last]).is_some()) {
                    writer.copy((start, end + 1));
                }
                from = end + 1;
            }
            writer.copy((from, class.heritage));
            writer.write(class.heritage, "\n{\n");
            let space = namespace.map(|(range, _)| writer.text_of(range) + ".").unwrap_or_default();
            let called = space + &writer.text_of(class.name);
            for method in &class.methods {
                let name = writer.text_of(method.name);
                let gives = writer.text_of(method.gives);
                writer.write(method.access.0, "    ");
                writer.copy(method.access);
                writer.write(method.access.1, " async ");
                writer.copy((method.gives.0, method.name.1));
                writer.write(method.name.1, "(");
                writer.copy(method.list);
                let given =
                    method.parameters.iter().map(|(_, name)| writer.text_of(*name)).collect::<Vec<_>>().join(", ");
                let given =
                    if given.is_empty() { "\"[]\"".to_owned() } else { format!("RemoteCall.answer([{given}])") };
                let call = format!("RemoteCall.send(\"{called}/{name}\", {given})");
                let body = if gives == "void" {
                    format!(")\n    {{\n        await {call};\n    }}\n")
                } else {
                    format!(") => RemoteCall.read<{gives}>(await {call});\n")
                };
                writer.write(method.name.0, &body);
            }
            writer.write(class.body.1, "}\n");
        }
    }

    Some(Lowered { text: writer.text, segments: writer.segments, errors: Vec::new(), tags: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: &str = "namespace App.Orders;\n\nimport Sharp.Web.Remote;\n\n// The shop's desk, which isn't a page.\npublic class OrderDesk : Remote\n{\n    public OrderDesk(private Database database) {}\n\n    public async List<Order> search(OrderSearch search, Map<string, int> counts) => [];\n\n    public async void pay(int id)\n    {\n    }\n\n    internal int count { get; } = 0;\n\n    private async void other() {}\n\n    internal async int counted() => 0;\n}\n";

    #[test]
    fn a_page_sends_each_public_async_method() {
        let proxy = lower_remote(DESK.as_bytes(), Side::Browser).map(|lowered| lowered.text).unwrap_or_default();
        let proxy = String::from_utf8_lossy(&proxy).into_owned();

        assert!(proxy.contains("public async List<Order> search(OrderSearch search, Map<string, int> counts) => RemoteCall.read<List<Order>>(await RemoteCall.send(\"App.Orders.OrderDesk/search\", RemoteCall.answer([search, counts])));"), "{proxy}");
        assert!(
            proxy.contains("await RemoteCall.send(\"App.Orders.OrderDesk/pay\", RemoteCall.answer([id]));"),
            "{proxy}"
        );
        assert!(proxy.contains("internal async int counted()"), "{proxy}");
        assert!(!proxy.contains("other") && !proxy.contains("Database database"), "{proxy}");
        assert!(!proxy.contains("import Sharp.Web.Remote;"), "{proxy}");
    }

    #[test]
    fn the_server_answers_a_call_by_its_name() {
        let class = lower_remote(DESK.as_bytes(), Side::Server).map(|lowered| lowered.text).unwrap_or_default();
        let class = String::from_utf8_lossy(&class).into_owned();

        assert!(class.contains("return RemoteCall.answer(await this.search(RemoteCall.given<OrderSearch>(sharpGiven, 0), RemoteCall.given<Map<string, int>>(sharpGiven, 1), ));"), "{class}");
        assert!(class.contains("await this.pay(RemoteCall.given<int>(sharpGiven, 0), );"), "{class}");
        assert!(class.contains("private Database database"), "{class}");
    }
}
