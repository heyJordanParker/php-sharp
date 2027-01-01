//! PHP#'s views, spec section 33.
//!
//! A `.sharphtml` file is markup, then one optional `@code { }` block of class members, and it lowers to a PHP#
//! class named for the file.
//!
//! [`lower`] reads the file's bytes and writes the PHP# source of that class, [`Lowered::text`], which the parser reads
//! in place of the file's own bytes. Each byte of that source is a copy of a byte of the file, or text the lowering
//! wrote at a place of the file, so [`Lowered::source_offset`] gives the file's offset of any offset of the source, and
//! every error the compiler finds in the lowered class points at the line and column of the `.sharphtml` file.

pub use self::components::Components;
pub use self::components::first_event;
pub use self::components::runs_in_browser;
use self::components::takes_attributes;
use self::elements::Attribute;
use self::elements::attribute_kind;
use self::elements::element;
pub use self::page::Drawn;
pub use self::page::Facts;
pub use self::page::Form;
pub use self::page::Handler;
pub use self::page::Printed;

mod components;
mod elements;
mod page;
mod tidy;

/// Whether the file named `name` is markup, a view that lowers to a PHP# class.
#[inline]
#[must_use]
pub fn is_markup_name(name: &[u8]) -> bool {
    name.last() == Some(&b'l') && name.ends_with(b".sharphtml")
}

/// Whether the file named `name` is PHP#, written as code in a `.sharp` file or as markup in a `.sharphtml` file.
#[inline]
#[must_use]
pub fn is_sharp_name(name: &[u8]) -> bool {
    match name.last() {
        Some(b'p') => name.ends_with(b".sharp"),
        Some(b'l') => name.ends_with(b".sharphtml"),
        _ => false,
    }
}

/// The folder that holds how PHP# declares what an app uses of its packages from npm, and the files it compiles.
pub const NPM_FOLDER: &[u8] = b"vendor/npm/";

/// A run of the lowered source and where it comes from in the file.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Segment {
    /// The offset in the lowered source where the run starts.
    pub generated: u32,
    /// The length of the run.
    pub length: u32,
    /// The offset in the file the run starts at.
    pub source: u32,
    /// Whether the run copies the bytes of the file from `source`, one for one, or is text the lowering wrote at the
    /// place `source` names.
    pub copied: bool,
}

/// A mistake in a `.sharphtml` file, at a place of the lowered source.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LoweringError {
    /// The offset in the lowered source where the mistake starts.
    pub start: u32,
    /// The offset in the lowered source where the mistake ends.
    pub end: u32,
    /// What the mistake is and what to write instead.
    pub message: String,
}

/// The PHP# class a `.sharphtml` file lowers to.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Lowered {
    /// The PHP# source of the class.
    pub text: Vec<u8>,
    /// Where each run of `text` comes from in the file, in order.
    pub segments: Vec<Segment>,
    /// The mistakes the lowering found in the file.
    pub errors: Vec<LoweringError>,
}

impl Lowered {
    /// The offset that stands for `source`, an offset in the file, which is exact where the lowered source is not.
    #[must_use]
    pub fn past_source(&self, source: u32) -> u32 {
        self.text.len() as u32 + 1 + source
    }

    /// The offset in the file of `generated`, an offset in the lowered source. `end` says the offset ends a span, which
    /// belongs to the run before it when the offset starts the next. An offset past the source is one that
    /// [`Self::past_source`] gave.
    #[must_use]
    pub fn source_offset(&self, generated: u32, end: bool) -> u32 {
        if let Some(source) = generated.checked_sub(self.text.len() as u32 + 1) {
            return source;
        }
        let index = self.segments.partition_point(|segment| {
            if end && generated > 0 { segment.generated < generated } else { segment.generated <= generated }
        });
        let Some(segment) = index.checked_sub(1).and_then(|index| self.segments.get(index)) else {
            return 0;
        };

        if segment.copied {
            segment.source + (generated - segment.generated).min(segment.length)
        } else {
            segment.source
        }
    }
}

/// Lowers the markup of a file to the class the browser runs, which draws the page in place of printing it.
///
/// `facts` is what the compiler knows of each expression of the file, from the class [`lower`] gives.
#[must_use]
pub fn lower_page(
    source: &[u8],
    class_name: &str,
    namespace: Option<&str>,
    facts: &Facts,
    components: &Components,
) -> Drawn {
    let mut parser = Parser { source, position: 0, block_depth: 0, problems: Vec::new() };
    let nodes = tidy::tidied(parser.nodes(&mut Vec::new()));

    page::written(source, class_name, namespace, &nodes, facts, components)
}

/// Lowers the markup of a file named `class_name`, in `namespace`, to a PHP# class. `components` is what the files of
/// the components it shows say of each.
#[must_use]
pub fn lower(source: &[u8], class_name: &str, namespace: Option<&str>, components: &Components) -> Lowered {
    let mut parser = Parser { source, position: 0, block_depth: 0, problems: Vec::new() };
    let nodes = tidy::tidied(parser.nodes(&mut Vec::new()));
    let mut emitter = Emitter {
        source,
        components,
        text: Vec::new(),
        segments: Vec::new(),
        errors: Vec::new(),
        pending: Vec::new(),
        pending_anchor: 0,
        builders: 0,
    };

    emitter.file(class_name, namespace, &nodes, &parser.problems);

    Lowered { text: emitter.text, segments: emitter.segments, errors: emitter.errors }
}

type Range = (usize, usize);

/// A part of the markup.
#[derive(Debug)]
enum Node {
    /// Text that prints as it is, and the offset it starts at.
    Text(usize, Vec<u8>),
    /// A comment of HTML or a doctype, which prints as it is and shows nothing.
    Hidden(Range),
    /// `@expr`, the expression.
    Expression(Range),
    /// `@if`, with each of its conditions and the block each one chooses, then the block of the `else`.
    If { at: usize, branches: Vec<(Range, Vec<Node>)>, otherwise: Option<Vec<Node>> },
    /// `@for`, with the text between its parentheses.
    For { at: usize, header: Range, body: Vec<Node> },
    /// `@match`, with its subject and each arm's pattern and block.
    Match { at: usize, subject: Range, arms: Vec<(Range, Vec<Node>)> },
    /// `@await`, which shows its block once what it waits for is there.
    Await(Await),
    /// A tag, an HTML element or, when its name starts with a capital letter, a component.
    Element(Element),
    /// The `@code { }` block, its members.
    Code(Range),
    /// `@import Name.Space;`, the name it imports.
    Import(Range),
    /// `@rendermode`, and the mode it names.
    RenderMode(Range),
    /// A mistake in the structure, at the place of `at`.
    Problem { at: usize, message: String },
}

#[derive(Debug)]
struct Await {
    at: usize,
    /// The name the block reads the value by, and whether the page may write it.
    name: Option<(Range, bool)>,
    value: Range,
    body: Vec<Node>,
    loading: Option<Vec<Node>>,
    catch: Option<Vec<Node>>,
}

#[derive(Debug)]
struct Element {
    at: usize,
    name: String,
    attributes: Vec<Attr>,
    children: Vec<Node>,
    /// What a component is given for each parameter that an element in it names with `slot`.
    slots: Vec<(String, Vec<Node>)>,
    /// It has no closing tag, as `<Input />`.
    is_single: bool,
}

#[derive(Debug)]
struct Attr {
    name: Range,
    value: Value,
}

#[derive(Debug)]
enum Value {
    None,
    Literal(Range),
    Expression(Range),
}

struct Parser<'source> {
    source: &'source [u8],
    position: usize,
    block_depth: usize,
    problems: Vec<(usize, String)>,
}

fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_name_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

impl Parser<'_> {
    fn peek(&self, offset: usize) -> Option<u8> {
        self.source.get(self.position + offset).copied()
    }

    fn starts_with(&self, text: &[u8]) -> bool {
        self.source[self.position..].starts_with(text)
    }

    fn skip_whitespace(&mut self) {
        while self.peek(0).is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.position += 1;
        }
    }

    /// The nodes up to the end of the file, the closing tag of an open element, or, in a block, its `}`.
    fn nodes(&mut self, open: &mut Vec<Vec<u8>>) -> Vec<Node> {
        let mut nodes = Vec::new();
        let mut text_start = self.position;

        while let Some(byte) = self.peek(0) {
            if self.block_depth > 0 && byte == b'}' {
                break;
            }

            let before = self.position;
            let found = match byte {
                b'<' if self.peek(1) == Some(b'/') => {
                    if self.closes_open_element(open) {
                        break;
                    }
                    Some(self.stray_closing_tag())
                }
                b'@' => self.at_sign(open),
                b'<' => self.tag(open),
                _ => None,
            };

            let Some(found) = found else {
                self.position = before + 1;
                continue;
            };

            if text_start < before {
                nodes.push(self.text(text_start, before));
            }
            nodes.extend(found);
            text_start = self.position;
        }

        if text_start < self.position {
            nodes.push(self.text(text_start, self.position));
        }

        nodes
    }

    fn text(&self, start: usize, end: usize) -> Node {
        Node::Text(start, self.source[start..end].to_vec())
    }

    fn closes_open_element(&self, open: &[Vec<u8>]) -> bool {
        let start = self.position + 2;
        let name = &self.source[start..self.name_end_with_dashes(start)];

        open.iter().any(|candidate| candidate == name)
    }

    /// A closing tag that closes no open element, which is a mistake.
    fn stray_closing_tag(&mut self) -> Vec<Node> {
        let at = self.position;
        let start = at + 2;
        let end = self.name_end_with_dashes(start);
        let name = String::from_utf8_lossy(&self.source[start..end]).into_owned();
        self.position = find(self.source, end, b">").map_or(self.source.len(), |close| close + 1);

        let message = if element_is_void(name.as_bytes()) {
            format!("`<{name}>` is a void element, which has no closing tag: write `<{name}>` alone.")
        } else {
            format!("`</{name}>` closes no open tag: write it only after a `<{name}>` that is open.")
        };

        vec![Node::Problem { at, message }]
    }

    /// What `@` at the position starts, or `None` for text.
    fn at_sign(&mut self, open: &mut Vec<Vec<u8>>) -> Option<Vec<Node>> {
        let at = self.position;

        if self.peek(1) == Some(b'@') {
            self.position += 2;
            return Some(vec![self.text(at, at + 1)]);
        }

        if self.peek(1) == Some(b'*') {
            let end = find(self.source, at + 2, b"*@");
            self.position = end.map_or(self.source.len(), |end| end + 2);
            if end.is_none() {
                self.problems.push((at, "A `@*` comment is closed by `*@`, which this file never writes.".into()));
            }
            return Some(Vec::new());
        }

        if at > 0 && is_name_part(self.source[at - 1]) {
            return None;
        }

        if self.peek(1) == Some(b'(') {
            let end = self.balanced(at + 1)?;
            self.position = end + 1;
            return Some(vec![Node::Expression((at + 2, end))]);
        }

        let word_start = at + 1;
        let word_end = self.name_end(word_start);
        if word_end == word_start {
            return None;
        }

        match &self.source[word_start..word_end] {
            b"if" => self.if_block(at, word_end, open).map(|node| vec![node]),
            b"for" => self.for_block(at, word_end, open).map(|node| vec![node]),
            b"match" => self.match_block(at, word_end, open).map(|node| vec![node]),
            b"await" => self.await_block(at, word_end, open).map(|node| vec![node]),
            b"code" => self.code_block(at, word_end).map(|node| vec![node]),
            b"rendermode" => {
                let end = find(self.source, word_end, b"\n").unwrap_or(self.source.len());
                self.position = end;

                Some(vec![Node::RenderMode((at, end))])
            }
            b"import" => {
                let end = find(self.source, word_end, b";")?;
                self.position = end + 1;
                let mut start = word_end;
                while self.source[start].is_ascii_whitespace() {
                    start += 1;
                }

                Some(vec![Node::Import((start, end))])
            }
            _ => {
                let end = self.implicit_expression(word_end);
                self.position = end;
                Some(vec![Node::Expression((word_start, end))])
            }
        }
    }

    fn name_end(&self, mut index: usize) -> usize {
        if self.source.get(index).is_some_and(|byte| is_name_start(*byte)) {
            while self.source.get(index).is_some_and(|byte| is_name_part(*byte)) {
                index += 1;
            }
        }
        index
    }

    fn name_end_with_dashes(&self, mut index: usize) -> usize {
        if self.source.get(index).is_some_and(u8::is_ascii_alphabetic) {
            while self.source.get(index).is_some_and(|byte| is_name_part(*byte) || *byte == b'-') {
                index += 1;
            }
        }
        index
    }

    /// The end of the expression `@name.member(argument)[index]` whose name ends at `index`.
    fn implicit_expression(&self, mut index: usize) -> usize {
        loop {
            match self.source.get(index) {
                Some(b'.') if self.source.get(index + 1).is_some_and(|byte| is_name_start(*byte)) => {
                    index = self.name_end(index + 1);
                }
                Some(b'(' | b'[') => match self.balanced(index) {
                    Some(close) => index = close + 1,
                    None => return index,
                },
                _ => return index,
            }
        }
    }

    /// The offset of the bracket that closes the one at `open`, with strings and nested brackets skipped.
    fn balanced(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut index = open;

        while let Some(byte) = self.source.get(index).copied() {
            match byte {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                b'"' | b'\'' | b'`' => index = self.string_end(index)?,
                b'/' if self.source.get(index + 1) == Some(&b'/') => {
                    index = find(self.source, index, b"\n").unwrap_or(self.source.len());
                    continue;
                }
                b'/' if self.source.get(index + 1) == Some(&b'*') => {
                    index = find(self.source, index + 2, b"*/")? + 1;
                }
                _ => {}
            }
            index += 1;
        }

        None
    }

    /// The offset of the quote that ends the string that starts at `open`.
    fn string_end(&self, open: usize) -> Option<usize> {
        let quote = self.source[open];
        let mut index = open + 1;

        while let Some(byte) = self.source.get(index).copied() {
            if byte == b'\\' {
                index += 2;
                continue;
            }
            if byte == quote {
                return Some(index);
            }
            index += 1;
        }

        None
    }

    /// The text between the parentheses at the position, which the position then follows.
    fn parenthesized(&mut self, at: usize, word: &str) -> Option<Range> {
        self.skip_whitespace();
        if self.peek(0) != Some(b'(') {
            self.problems.push((at, format!("`@{word}` is followed by its condition in parentheses.")));
            return None;
        }
        let Some(close) = self.balanced(self.position) else {
            self.problems.push((at, format!("The `(` of `@{word}` is never closed by a `)`.")));
            self.position = self.source.len();
            return None;
        };
        let range = (self.position + 1, close);
        self.position = close + 1;
        Some(range)
    }

    /// The nodes of the block at the position, which starts with `{`, up to and including its `}`.
    fn block(&mut self, at: usize, word: &str, open: &mut Vec<Vec<u8>>) -> Option<Vec<Node>> {
        self.skip_whitespace();
        if self.peek(0) != Some(b'{') {
            self.problems
                .push((at, format!("`@{word}` is followed by its markup in braces, as `@{word} (…) {{ … }}`.")));
            return None;
        }
        self.position += 1;
        self.block_depth += 1;
        let nodes = self.nodes(open);
        self.block_depth -= 1;
        if self.peek(0) == Some(b'}') {
            self.position += 1;
        } else {
            self.problems.push((at, format!("The `{{` of `@{word}` is never closed by a `}}`.")));
        }
        Some(nodes)
    }

    fn if_block(&mut self, at: usize, word_end: usize, open: &mut Vec<Vec<u8>>) -> Option<Node> {
        self.position = word_end;
        let mut branches = Vec::new();
        let mut otherwise = None;
        let mut condition = self.parenthesized(at, "if")?;

        loop {
            let nodes = self.block(at, "if", open)?;
            branches.push((condition, nodes));

            let after_block = self.position;
            self.skip_whitespace();
            if !self.starts_with(b"else") || self.peek(4).is_some_and(is_name_part) {
                self.position = after_block;
                break;
            }
            self.position += 4;
            self.skip_whitespace();

            if self.starts_with(b"if") && !self.peek(2).is_some_and(is_name_part) {
                self.position += 2;
                condition = self.parenthesized(at, "if")?;
                continue;
            }

            otherwise = Some(self.block(at, "else", open)?);
            break;
        }

        Some(Node::If { at, branches, otherwise })
    }

    fn for_block(&mut self, at: usize, word_end: usize, open: &mut Vec<Vec<u8>>) -> Option<Node> {
        self.position = word_end;
        let header = self.parenthesized(at, "for")?;
        let body = self.block(at, "for", open)?;

        Some(Node::For { at, header, body })
    }

    fn match_block(&mut self, at: usize, word_end: usize, open: &mut Vec<Vec<u8>>) -> Option<Node> {
        self.position = word_end;
        let subject = self.parenthesized(at, "match")?;
        self.skip_whitespace();
        if self.peek(0) != Some(b'{') {
            self.problems.push((at, "`@match (…)` is followed by its arms in braces.".into()));
            return None;
        }
        self.position += 1;

        let mut arms = Vec::new();
        loop {
            self.skip_whitespace();
            match self.peek(0) {
                Some(b',') => {
                    self.position += 1;
                    continue;
                }
                Some(b'}') => {
                    self.position += 1;
                    break;
                }
                None => {
                    self.problems.push((at, "The `{` of `@match` is never closed by a `}`.".into()));
                    break;
                }
                Some(_) => {}
            }

            let pattern_start = self.position;
            let Some(arrow) = find(self.source, pattern_start, b"=>") else {
                self.problems.push((pattern_start, "A `@match` arm is written `pattern => { markup }`.".into()));
                self.position = self.source.len();
                break;
            };
            self.position = arrow + 2;
            let mut pattern_end = arrow;
            while pattern_end > pattern_start && self.source[pattern_end - 1].is_ascii_whitespace() {
                pattern_end -= 1;
            }
            let Some(nodes) = self.block(pattern_start, "match", open) else {
                break;
            };
            arms.push(((pattern_start, pattern_end), nodes));
        }

        Some(Node::Match { at, subject, arms })
    }

    fn await_block(&mut self, at: usize, word_end: usize, open: &mut Vec<Vec<u8>>) -> Option<Node> {
        self.position = word_end;
        let (start, end) = self.parenthesized(at, "await")?;
        let (name, value) = self.named_value(start, end);
        let body = self.block(at, "await", open)?;
        let mut node = Await { at, name, value, body, loading: None, catch: None };
        loop {
            let after = self.position;
            self.skip_whitespace();
            let start = self.position;
            let word = &self.source[start..self.name_end(start)];
            let (word, held) = match word {
                b"loading" if node.loading.is_none() => ("loading", &mut node.loading),
                b"catch" if node.catch.is_none() => ("catch", &mut node.catch),
                _ => {
                    self.position = after;
                    break;
                }
            };
            self.position += word.len();
            *held = Some(self.block(at, word, open)?);
        }

        Some(Node::Await(node))
    }

    /// The name of `const name = value` and whether it is `let`, then the value, which may stand alone.
    fn named_value(&self, start: usize, end: usize) -> (Option<(Range, bool)>, Range) {
        let blank =
            |from: usize| from + self.source[from..end].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        let first = blank(start);
        let word = self.name_end(first).min(end);
        let writes = match &self.source[first..word] {
            b"const" => false,
            b"let" => true,
            _ => return (None, (first, end)),
        };
        let name = blank(word);
        let after = self.name_end(name).min(end);
        let equals = blank(after);
        if after == name || self.source.get(equals) != Some(&b'=') {
            return (None, (first, end));
        }

        (Some(((name, after), writes)), (blank(equals + 1), end))
    }

    fn code_block(&mut self, at: usize, word_end: usize) -> Option<Node> {
        self.position = word_end;
        self.skip_whitespace();
        if self.peek(0) != Some(b'{') {
            self.problems.push((at, "`@code` is followed by its class members in braces, as `@code { … }`.".into()));
            return None;
        }
        let Some(close) = self.balanced(self.position) else {
            self.problems.push((at, "The `{` of `@code` is never closed by a `}`.".into()));
            self.position = self.source.len();
            return None;
        };
        let start = self.position + 1;
        self.position = close + 1;

        Some(Node::Code((start, close)))
    }

    /// The element or component the `<` at the position opens, or `None` for text.
    fn tag(&mut self, open: &mut Vec<Vec<u8>>) -> Option<Vec<Node>> {
        let at = self.position;

        if self.starts_with(b"<!--") {
            let end = find(self.source, at + 4, b"-->").map_or(self.source.len(), |end| end + 3);
            self.position = end;
            return Some(vec![Node::Hidden((at, end))]);
        }
        if self.peek(1) == Some(b'!') {
            let end = find(self.source, at, b">").map_or(self.source.len(), |end| end + 1);
            self.position = end;
            return Some(vec![Node::Hidden((at, end))]);
        }

        let name_start = at + 1;
        let name_end = self.name_end_with_dashes(name_start);
        if name_end == name_start {
            return None;
        }
        self.position = name_end;

        let mut attributes = Vec::new();
        let mut self_closing = false;
        let mut closed = false;

        loop {
            self.skip_whitespace();
            match self.peek(0) {
                None => break,
                Some(b'>') => {
                    self.position += 1;
                    closed = true;
                    break;
                }
                Some(b'/') if self.peek(1) == Some(b'>') => {
                    self.position += 2;
                    self_closing = true;
                    closed = true;
                    break;
                }
                Some(_) => {
                    let attribute = self.attribute();
                    attributes.push(attribute);
                }
            }
        }

        let written = self.source[name_start..name_end].to_vec();
        let shown = String::from_utf8_lossy(&written).into_owned();
        let mut element =
            Element { at, name: shown.clone(), attributes, children: Vec::new(), slots: Vec::new(), is_single: true };

        if !closed {
            self.problems.push((at, format!("The tag `<{shown}` is never closed by a `>`.")));
            return Some(vec![Node::Element(element)]);
        }

        let component = written.first().is_some_and(u8::is_ascii_uppercase);
        if self_closing || (!component && element_is_void(&written)) {
            return Some(vec![Node::Element(element)]);
        }

        element.is_single = false;
        open.push(written.clone());
        if !component && (written == b"script" || written == b"style") {
            let end = find_closing(self.source, self.position, &written).unwrap_or(self.source.len());
            element.children.push(self.text(self.position, end));
            self.position = end;
        } else {
            element.children = self.nodes(open);
            if component {
                self.take_slots(&mut element);
            }
        }
        open.pop();

        let mut nodes = vec![Node::Element(element)];
        if self.starts_with(b"</") {
            let start = self.position + 2;
            let end = self.name_end_with_dashes(start);
            if self.source[start..end] == written[..] {
                self.position = find(self.source, end, b">").map_or(self.source.len(), |close| close + 1);
            } else {
                let found = String::from_utf8_lossy(&self.source[start..end]).into_owned();
                let message = format!("`<{shown}>` is not closed: write `</{shown}>` before `</{found}>`.");
                nodes.push(Node::Problem { at, message });
            }
        } else {
            let message = format!("`<{shown}>` is not closed: write `</{shown}>` after its content.");
            nodes.push(Node::Problem { at, message });
        }

        Some(nodes)
    }

    /// Takes the children out that are written for a parameter of the component, each under the parameter's name.
    fn take_slots(&self, element: &mut Element) {
        for mut node in std::mem::take(&mut element.children) {
            let named = if let Node::Element(child) = &mut node {
                let slot = child.attributes.iter().position(|attribute| {
                    self.source[attribute.name.0..attribute.name.1] == *b"slot"
                        && matches!(attribute.value, Value::Literal(_))
                });
                slot.map(|at| child.attributes.remove(at))
            } else {
                None
            };
            let Some(Attr { value: Value::Literal((start, end)), .. }) = named else {
                element.children.push(node);
                continue;
            };
            let name = String::from_utf8_lossy(&self.source[start..end]).into_owned();
            match element.slots.iter_mut().find(|(held, _)| *held == name) {
                Some((_, nodes)) => nodes.push(node),
                None => element.slots.push((name, vec![node])),
            }
        }
    }

    fn attribute(&mut self) -> Attr {
        let start = self.position;
        while self
            .peek(0)
            .is_some_and(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b'=' | b'>' | b'"' | b'\''))
        {
            if self.peek(0) == Some(b'/') && self.peek(1) == Some(b'>') {
                break;
            }
            self.position += 1;
        }
        if self.position == start {
            self.position += 1;
        }
        let name = (start, self.position);

        let after_name = self.position;
        self.skip_whitespace();
        if self.peek(0) != Some(b'=') {
            self.position = after_name;
            return Attr { name, value: Value::None };
        }
        self.position += 1;
        self.skip_whitespace();

        let value = match self.peek(0) {
            Some(quote @ (b'"' | b'\'')) => {
                let begin = self.position + 1;
                let end = self.source[begin..]
                    .iter()
                    .position(|byte| *byte == quote)
                    .map_or(self.source.len(), |end| begin + end);
                self.position = (end + 1).min(self.source.len());
                Value::Literal((begin, end))
            }
            Some(b'@') if self.peek(1) == Some(b'(') => match self.balanced(self.position + 1) {
                Some(close) => {
                    let range = (self.position + 2, close);
                    self.position = close + 1;
                    Value::Expression(range)
                }
                None => {
                    self.position = self.source.len();
                    Value::None
                }
            },
            Some(b'@') if self.peek(1) == Some(b'`') => {
                let begin = self.position + 1;
                let end = self.string_end(begin).map_or(self.source.len(), |end| end + 1);
                self.position = end;
                Value::Expression((begin, end))
            }
            Some(b'@') => {
                let begin = self.position + 1;
                let end = self.implicit_expression(self.name_end(begin));
                self.position = end;
                Value::Expression((begin, end))
            }
            _ => {
                let begin = self.position;
                while self.peek(0).is_some_and(|byte| !byte.is_ascii_whitespace() && byte != b'>') {
                    if self.peek(0) == Some(b'/') && self.peek(1) == Some(b'>') {
                        break;
                    }
                    self.position += 1;
                }
                Value::Literal((begin, self.position))
            }
        };

        Attr { name, value }
    }
}

fn find(source: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    source.get(from..)?.windows(needle.len()).position(|window| window == needle).map(|index| from + index)
}

fn find_closing(source: &[u8], from: usize, name: &[u8]) -> Option<usize> {
    let mut index = from;
    while let Some(found) = find(source, index, b"</") {
        if source[found + 2..].starts_with(name) {
            return Some(found);
        }
        index = found + 2;
    }
    None
}

fn element_is_void(name: &[u8]) -> bool {
    element(name).is_some_and(|element| element.void)
}

struct Emitter<'source> {
    source: &'source [u8],
    components: &'source Components,
    text: Vec<u8>,
    segments: Vec<Segment>,
    errors: Vec<LoweringError>,
    pending: Vec<u8>,
    pending_anchor: usize,
    builders: usize,
}

const IMPORTS: &str = "import Sharp.Net.Url;\nimport Sharp.Text.Component;\nimport Sharp.Text.Html;\nimport Sharp.Text.Markup;\nimport Sharp.Text.View;\n";

struct Parameter {
    declaration: Range,
    default: Option<Range>,
}

impl Emitter<'_> {
    fn scaffold(&mut self, anchor: usize, text: &str) {
        let segment = Segment {
            generated: self.text.len() as u32,
            length: text.len() as u32,
            source: anchor as u32,
            copied: false,
        };
        self.segments.push(segment);
        self.text.extend_from_slice(text.as_bytes());
    }

    fn copy(&mut self, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let segment = Segment {
            generated: self.text.len() as u32,
            length: (end - start) as u32,
            source: start as u32,
            copied: true,
        };
        self.segments.push(segment);
        self.text.extend_from_slice(&self.source[start..end]);
    }

    fn error(&mut self, anchor: usize, message: String) {
        let start = self.text.len() as u32;
        self.scaffold(anchor, " ");
        self.errors.push(LoweringError { start, end: start + 1, message });
    }

    fn file(&mut self, class_name: &str, namespace: Option<&str>, nodes: &[Node], problems: &[(usize, String)]) {
        if let Some(namespace) = namespace.filter(|namespace| !namespace.is_empty()) {
            self.scaffold(0, &format!("namespace {namespace};\n\n"));
        }
        self.scaffold(0, IMPORTS);
        for node in nodes {
            if let Node::Import((start, end)) = node {
                // Every view has these, and it may name one all the same.
                let line = [b"import ", &self.source[*start..*end], b";\n"].concat();
                if find(IMPORTS.as_bytes(), 0, &line).is_some() {
                    continue;
                }
                self.scaffold(*start, "import ");
                self.copy(*start, *end);
                self.scaffold(*end, ";\n");
            }
        }
        self.scaffold(0, &format!("\n[View]\npublic final class {class_name} : Component\n{{\n"));

        for (at, message) in problems {
            self.error(*at, message.clone());
        }

        let code = nodes.iter().find_map(|node| match node {
            Node::Code(range) => Some(*range),
            _ => None,
        });
        let mut parameters = Vec::new();
        if let Some((start, end)) = code {
            self.members(start, end, &mut parameters);
        }
        self.constructor(class_name, &parameters);

        self.scaffold(0, "\n    public Html render()\n    {\n        const markup = new Markup();\n");
        self.nodes(nodes, "markup");
        self.flush("markup");
        self.scaffold(0, "        return markup.build();\n    }\n}\n");
    }

    /// Copies the members of the `@code` block, and sets aside each `[Parameter]` property for the constructor.
    fn members(&mut self, start: usize, end: usize, parameters: &mut Vec<Parameter>) {
        let mut index = start;

        while index < end {
            while index < end && self.source[index].is_ascii_whitespace() {
                index += 1;
            }
            if index >= end {
                break;
            }

            let member_end = member_end(self.source, index, end);

            if self.source[index..member_end].starts_with(b"[Parameter]") {
                let mut begin = index + b"[Parameter]".len();
                while self.source[begin].is_ascii_whitespace() {
                    begin += 1;
                }
                let (declaration_end, default) = split_default(self.source, begin, member_end);

                if !accessors_are_get_init(&self.source[begin..declaration_end]) {
                    self.error(
                        index,
                        "A `[Parameter]` property is written `{ get; init; }`, so a caller sets it once: write `public string title { get; init; }`."
                            .into(),
                    );
                }
                parameters.push(Parameter { declaration: (begin, declaration_end), default });
            } else {
                self.scaffold(index, "    ");
                self.copy(index, member_end);
                self.scaffold(member_end, "\n");
            }

            index = member_end;
        }
    }

    fn constructor(&mut self, class_name: &str, parameters: &[Parameter]) {
        let takes_attributes = takes_attributes(self.source);
        if parameters.is_empty() && !takes_attributes {
            return;
        }

        let anchor = parameters.first().map_or(0, |first| first.declaration.0);
        self.scaffold(anchor, &format!("\n    public {class_name}(\n"));
        let required = parameters.iter().filter(|parameter| parameter.default.is_none());
        let optional = parameters.iter().filter(|parameter| parameter.default.is_some());

        for parameter in required.chain(optional) {
            self.scaffold(parameter.declaration.0, "        ");
            let (start, end) = parameter.declaration;
            let name = keyword(&self.source[start..end]).map_or(start, |at| start + at);
            self.copy(start, name);
            if name > start {
                self.scaffold(name, "@");
            }
            self.copy(name, end);
            if let Some((start, end)) = parameter.default {
                self.scaffold(start, " = ");
                self.copy(start, end);
            }
            self.scaffold(parameter.declaration.1, ",\n");
        }

        if takes_attributes {
            self.scaffold(anchor, "        public Html? attributes { get; init; } = null,\n");
        }
        self.scaffold(anchor, "    ) {}\n");
    }

    fn flush(&mut self, builder: &str) {
        if self.pending.is_empty() {
            return;
        }

        let pending = std::mem::take(&mut self.pending);
        let text = escape(&pending);
        let anchor = self.pending_anchor;
        self.scaffold(anchor, &format!("        {builder}.text(Html.raw(\"{text}\"));\n"));
    }

    fn literal(&mut self, anchor: usize, text: &[u8]) {
        if self.pending.is_empty() {
            self.pending_anchor = anchor;
        }
        self.pending.extend_from_slice(text);
    }

    fn nodes(&mut self, nodes: &[Node], builder: &str) {
        for node in nodes {
            self.node(node, builder);
        }
    }

    fn node(&mut self, node: &Node, builder: &str) {
        match node {
            Node::Text(at, text) => self.literal(*at, text),
            Node::Hidden((start, end)) => {
                let text = self.source[*start..*end].to_vec();
                self.literal(*start, &text);
            }
            Node::Expression((start, end)) => {
                self.flush(builder);
                self.scaffold(*start, &format!("        {builder}.text("));
                self.copy(*start, *end);
                self.scaffold(*end, ");\n");
            }
            Node::If { at, branches, otherwise } => {
                self.flush(builder);
                for (index, ((start, end), body)) in branches.iter().enumerate() {
                    self.scaffold(*at, if index == 0 { "        if (" } else { " else if (" });
                    self.copy(*start, *end);
                    self.scaffold(*end, ") {\n");
                    self.nodes(body, builder);
                    self.flush(builder);
                    self.scaffold(*at, "        }");
                }
                if let Some(body) = otherwise {
                    self.scaffold(*at, " else {\n");
                    self.nodes(body, builder);
                    self.flush(builder);
                    self.scaffold(*at, "        }");
                }
                self.scaffold(*at, "\n");
            }
            Node::For { at, header, body } => {
                self.flush(builder);
                self.scaffold(*at, "        for (");
                self.copy(header.0, header.1);
                self.scaffold(header.1, ") {\n");
                self.nodes(body, builder);
                self.flush(builder);
                self.scaffold(*at, "        }\n");
            }
            Node::Match { at, subject, arms } => {
                self.flush(builder);
                self.scaffold(*at, "        match (");
                self.copy(subject.0, subject.1);
                self.scaffold(subject.1, ") {\n");
                for ((start, end), body) in arms {
                    self.scaffold(*start, "            ");
                    self.copy(*start, *end);
                    self.scaffold(*end, " => {\n");
                    self.nodes(body, builder);
                    self.flush(builder);
                    self.scaffold(*end, "            },\n");
                }
                self.scaffold(*at, "        }\n");
            }
            Node::Await(waited) => self.awaited(waited, builder),
            Node::Element(element) => self.element(element, builder),
            Node::RenderMode((at, end)) => {
                self.flush(builder);
                if self.source[*at..*end].trim_ascii_end() != components::RENDER_MODE {
                    self.error(*at, "`@rendermode` takes one mode: write `@rendermode InteractiveWebAssembly`.".into());
                } else if !runs_in_browser(self.source) {
                    self.error(*at, "`@rendermode` is a page's first line: move it to the top of the file.".into());
                }
                self.scaffold(*at, &format!("        {builder}.inBrowser();\n"));
            }
            Node::Code(_) | Node::Import(_) => {}
            Node::Problem { at, message } => self.error(*at, message.clone()),
        }
    }

    /// Writes the block as what it gives once the value is there, which the response waits for.
    fn awaited(&mut self, waited: &Await, builder: &str) {
        let at = waited.at;
        self.flush(builder);
        if let Some(loading) = &waited.loading {
            self.scaffold(at, &format!("        if ({builder}.runs) {{\n"));
            self.nodes(loading, builder);
            self.flush(builder);
            self.scaffold(at, "        }\n");
        }
        self.builders += 1;
        let (load, held) = (format!("load{}", self.builders), format!("loaded{}", self.builders));
        let catches = waited.catch.is_some();
        self.scaffold(
            at,
            &format!("        const {load} = async () => {{\n            const {held} = new Markup();\n"),
        );
        if catches {
            self.scaffold(at, "            try {\n");
        }
        if let Some(((start, end), writes)) = waited.name {
            self.scaffold(at, if writes { "            let " } else { "            const " });
            self.copy(start, end);
            self.scaffold(at, " = await (");
            self.copy(waited.value.0, waited.value.1);
            self.scaffold(at, &format!(");\n            {held}.answer("));
            self.copy(start, end);
            self.scaffold(at, ");\n");
        } else {
            self.scaffold(at, "            await (");
            self.copy(waited.value.0, waited.value.1);
            self.scaffold(at, &format!(");\n            {held}.answer(null);\n"));
        }
        self.nodes(&waited.body, &held);
        self.flush(&held);
        self.scaffold(at, &format!("\n            return await {held}.loaded();\n"));
        if let Some(catch) = &waited.catch {
            let failed = format!("failed{}", self.builders);
            self.scaffold(
                at,
                &format!("            }} catch (Throwable {failed}Cause) {{\n            const {failed} = new Markup();\n            {failed}.failed({failed}Cause);\n"),
            );
            self.nodes(catch, &failed);
            self.flush(&failed);
            self.scaffold(at, &format!("\n            return await {failed}.loaded();\n            }}\n"));
        }
        self.scaffold(at, &format!("        }};\n        {builder}.load({load}());\n"));
    }

    fn element(&mut self, element: &Element, builder: &str) {
        let name = element.name.clone();

        if name.chars().next().is_some_and(|first| first.is_ascii_uppercase()) {
            self.component(element, &name, builder);
            return;
        }

        let known = self::elements::element(name.as_bytes());
        if known.is_none() {
            let suggestion = capitalized(&name);
            self.error(
                element.at,
                format!("`<{name}>` is not an HTML element: write a component's name with a capital letter, as `<{suggestion}>`."),
            );
        }

        self.literal(element.at, format!("<{name}").as_bytes());
        // A browser takes the first of two attributes of one name, and the caller's goes before the component's own.
        let (given, own): (Vec<&Attr>, Vec<&Attr>) =
            element.attributes.iter().partition(|attribute| self.is_attributes(attribute));
        self.html_attributes(&name, given.into_iter().chain(own).collect(), builder);
        self.literal(element.at, b">");
        if !known.is_some_and(|known| known.void) {
            self.nodes(&element.children, builder);
            self.literal(element.at, format!("</{name}>").as_bytes());
        }
    }

    /// Prints the attributes, and a `@bind` after the value its field stands for, as a radio button's does.
    fn html_attributes(&mut self, element: &str, mut attributes: Vec<&Attr>, builder: &str) {
        attributes.sort_by_key(|attribute| self.is_named(attribute, "@bind"));
        let stands_for = self.value_of(&attributes, builder);
        for attribute in attributes {
            self.html_attribute(element, attribute, &stands_for, builder);
        }
    }

    fn is_named(&self, attribute: &Attr, name: &str) -> bool {
        self.source[attribute.name.0..attribute.name.1] == *name.as_bytes()
    }

    /// The value that a tag with a `@bind` says its field stands for, or `null`.
    fn value_of(&self, attributes: &[&Attr], builder: &str) -> String {
        let value = attributes
            .iter()
            .find(|attribute| self.is_named(attribute, "value"))
            .filter(|_| attributes.iter().any(|attribute| self.is_named(attribute, "@bind")));
        match value.map(|value| &value.value) {
            Some(Value::Literal((start, end))) => {
                format!("\"{}\"", escape(page::decoded(&self.source[*start..*end]).as_bytes()))
            }
            Some(Value::Expression(_)) => format!("{builder}.lastValue"),
            Some(Value::None) | None => "null".to_owned(),
        }
    }

    fn html_attribute(&mut self, element: &str, attribute: &Attr, stands_for: &str, builder: &str) {
        let name = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
        let at = attribute.name.0;

        if self.is_attributes(attribute) {
            self.flush(builder);
            self.scaffold(at, &format!("        {builder}.attributes(this.attributes);\n"));
            return;
        }
        if name.starts_with('@') {
            self.directive(&name, attribute, stands_for, builder);
            return;
        }

        // A component hands on what its element takes, which its own file says.
        let kind = if element.is_empty() {
            Some(elements::attribute_kind_of_any(&name))
        } else {
            attribute_kind(element, &name)
        };
        let Some(kind) = kind else {
            self.error(
                at,
                format!(
                    "`<{element}>` has no attribute `{name}` in the HTML standard: write one it lists, or `data-{name}` for your own data."
                ),
            );
            return;
        };

        match (&attribute.value, kind) {
            (Value::None, Attribute::Flag) => self.literal(at, format!(" {name}").as_bytes()),
            (Value::None, _) => self.literal(at, format!(" {name}=\"\"").as_bytes()),
            (Value::Literal((start, end)), kind) => {
                let value = String::from_utf8_lossy(&self.source[*start..*end]).into_owned();
                let scheme = value.trim_start().split(':').next().unwrap_or("").to_ascii_lowercase();
                if kind == Attribute::Url
                    && value.contains(':')
                    && matches!(scheme.as_str(), "javascript" | "data" | "vbscript")
                {
                    self.error(
                        *start,
                        format!(
                            "`{name}` takes no `{scheme}:` URL, which runs script in the page: write a link to a page, as `{name}=\"/orders\"`."
                        ),
                    );
                    return;
                }
                self.literal(at, format!(" {name}=\"").as_bytes());
                let bytes = self.source[*start..*end].to_vec();
                self.literal(*start, &bytes);
                self.literal(*end, b"\"");
            }
            (Value::Expression((start, end)), kind) => {
                self.flush(builder);
                let method = match kind {
                    Attribute::Flag => "flag",
                    Attribute::Url => "url",
                    Attribute::Text => "attribute",
                };
                if name == "value" && stands_for.ends_with("lastValue") {
                    self.scaffold(at, &format!("        {builder}.valued("));
                } else {
                    self.scaffold(at, &format!("        {builder}.{method}(Html.raw(\"{name}\"), "));
                }
                self.copy(*start, *end);
                self.scaffold(*end, ");\n");
            }
        }
    }

    /// An attribute that starts with `@`, which says what the page does with the element in the browser. The server
    /// checks what it holds and prints none of it, but for the value a field is bound to.
    fn directive(&mut self, name: &str, attribute: &Attr, stands_for: &str, builder: &str) {
        let at = attribute.name.0;
        let Value::Expression((start, end)) = attribute.value else {
            self.error(at, format!("`{name}` takes an expression: write `{name}=@this.…`."));
            return;
        };
        let call = match name {
            "@key" => "key",
            "@attach" => "attach",
            "@props" => "props",
            "@bind" => {
                self.flush(builder);
                self.scaffold(at, &format!("        {builder}.bound({stands_for}, "));
                self.copy(start, end);
                self.scaffold(end, ");\n");

                return;
            }
            _ if let Some(check) = elements::event_check(name) => {
                if self.takes_event((start, end)) {
                    check
                } else {
                    "onAny"
                }
            }
            _ => {
                self.error(
                    at,
                    format!("`{name}` is no directive: write `@key`, `@bind`, `@attach`, or an event of HTML, as `@onclick`."),
                );

                return;
            }
        };
        self.scaffold(at, &format!("        if ({builder}.runs) {{\n            {builder}.{call}("));
        self.copy(start, end);
        self.scaffold(end, ");\n        }\n");
    }

    /// Whether the function takes the event, as it is written in the tag or in the `@code` block.
    fn takes_event(&self, (start, end): Range) -> bool {
        let value = self.source[start..end].trim_ascii();
        let value = value.strip_prefix(b"async").map_or(value, <[u8]>::trim_ascii_start);
        if value.starts_with(b"(") {
            return !value[1..].trim_ascii_start().starts_with(b")");
        }
        if find(value, 0, b"=>").is_some() {
            return true;
        }
        let Some(name) = value.strip_prefix(b"this.") else {
            return false;
        };
        let mut from = 0;
        while let Some(at) = find(self.source, from, name) {
            from = at + name.len();
            let after = self.source[from..].trim_ascii_start();
            let before = self.source[..at].trim_ascii_end();
            if at + name.len() != end && before.len() < at && before.last() != Some(&b'.') {
                if let Some(taken) = after.strip_prefix(b"(") {
                    return !taken.trim_ascii_start().starts_with(b")");
                }
                // A property that holds a function, whose type ends in what it takes.
                if let Some(held) = before.strip_suffix(b">") {
                    return !held.trim_ascii_end().ends_with(b"()");
                }
            }
        }

        false
    }

    /// Whether the attribute is `@attributes`, which stands for those the component was given.
    fn is_attributes(&self, attribute: &Attr) -> bool {
        self.source[attribute.name.0..attribute.name.1] == *b"@attributes" && matches!(attribute.value, Value::None)
    }

    fn component(&mut self, element: &Element, name: &str, builder: &str) {
        self.flush(builder);
        let mut handed = Vec::new();
        for attribute in &element.attributes {
            let written = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
            if written == "@key" {
                self.directive(&written, attribute, "null", builder);
            } else if written == "@attach" {
                self.error(
                    attribute.name.0,
                    "`@attach` takes an element of HTML: write it on one in the component.".into(),
                );
            } else if self.components.hands_on(name, &written) {
                handed.push(attribute);
            } else if written.starts_with('@') && self.components.is_package(name) {
                let event = written.trim_start_matches("@on");
                let message = format!(
                    "`<{name}>` is a component of a package, which takes its own props: write `on{}=@…` in place of `{written}`.",
                    capitalized(event)
                );
                self.error(attribute.name.0, message);
            } else if written.starts_with('@') && self.components.keeps(name) {
                let message = format!(
                    "`<{name}>` hands no `{written}` on: write `@attributes` on the element of it that takes what a tag of it gives."
                );
                self.error(attribute.name.0, message);
            } else if written.starts_with('@') {
                self.directive(&written, attribute, "null", builder);
            }
        }

        let is_given = !element.children.is_empty() || !element.is_single && self.components.needs_content(name);
        let content = is_given.then_some(("content", &element.children));
        let slots = element.slots.iter().map(|(name, nodes)| (name.as_str(), nodes));
        let mut contents = Vec::new();
        for (name, nodes) in slots.chain(content) {
            self.builders += 1;
            let child = format!("child{}", self.builders);
            self.scaffold(element.at, &format!("        const {child} = new Markup();\n"));
            self.nodes(nodes, &child);
            self.flush(&child);
            contents.push((name, child));
        }
        if !handed.is_empty() {
            self.builders += 1;
            let child = format!("child{}", self.builders);
            self.scaffold(element.at, &format!("        const {child} = new Markup();\n"));
            self.html_attributes("", handed, &child);
            self.flush(&child);
            contents.push(("attributes", child));
        }

        self.scaffold(element.at, &format!("        {builder}.component(new {name}("));
        let mut first = true;
        for attribute in &element.attributes {
            let argument = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
            if argument.starts_with('@') || self.components.hands_on(name, &argument) {
                continue;
            }
            if !first {
                self.scaffold(attribute.name.0, ", ");
            }
            first = false;
            self.scaffold(attribute.name.0, &format!("{argument}: "));
            match &attribute.value {
                Value::None => self.scaffold(attribute.name.1, "true"),
                Value::Literal((start, end)) => {
                    let written = &self.source[*start..*end];
                    let held = self.components.literal(name, &argument, &String::from_utf8_lossy(written));
                    let held = held.unwrap_or_else(|| format!("\"{}\"", escape(written)));
                    self.scaffold(*start, &held);
                }
                Value::Expression((start, end)) => self.copy(*start, *end),
            }
        }
        for (name, child) in contents {
            if !first {
                self.scaffold(element.at, ", ");
            }
            first = false;
            self.scaffold(element.at, &format!("{name}: {child}.build()"));
        }
        self.scaffold(element.at, "));\n");
    }
}

/// The attributes of HTML whose names are keywords, which a parameter of PHP# takes with an `@` before them.
const KEYWORDS: [&[u8]; 5] = [b"class", b"for", b"default", b"async", b"is"];

/// Where the name of the declared property starts, if it is one of [`KEYWORDS`].
fn keyword(declaration: &[u8]) -> Option<usize> {
    let end = declaration.iter().rposition(|byte| *byte == b'{').unwrap_or(declaration.len());
    let declared = declaration[..end].trim_ascii_end();
    let start = declared.iter().rposition(|byte| !is_name_part(*byte))? + 1;

    (declared[start - 1] != b'@' && KEYWORDS.contains(&&declared[start..])).then_some(start)
}

fn capitalized(name: &str) -> String {
    let mut characters = name.chars();
    characters.next().map_or_else(String::new, |first| format!("{}{}", first.to_ascii_uppercase(), characters.as_str()))
}

/// `bytes` as the inside of a PHP# string literal.
fn escape(bytes: &[u8]) -> String {
    let mut escaped = String::new();
    for character in String::from_utf8_lossy(bytes).chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '$' => escaped.push_str("\\$"),
            character => escaped.push(character),
        }
    }
    escaped
}

/// The end of the class member that starts at `start`: after its `;`, or after its closing `}` when it has a body.
fn member_end(source: &[u8], start: usize, limit: usize) -> usize {
    let mut depth = 0usize;
    let mut index = start;

    while index < limit {
        match source[index] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let mut after = index + 1;
                    while after < limit && source[after].is_ascii_whitespace() {
                        after += 1;
                    }
                    // Only a property has its default after its `}`.
                    if source.get(after) != Some(&b'=') || source.get(after + 1) == Some(&b'>') {
                        return index + 1;
                    }
                }
            }
            b';' if depth == 0 => return index + 1,
            quote @ (b'"' | b'\'' | b'`') => {
                index += 1;
                while index < limit && source[index] != quote {
                    if source[index] == b'\\' {
                        index += 1;
                    }
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }

    limit
}

/// Splits `public T name { get; init; } = default;` after the accessors: the declaration, and the default's range.
fn split_default(source: &[u8], start: usize, end: usize) -> (usize, Option<Range>) {
    let mut depth = 0usize;
    let mut index = start;

    while index < end {
        match source[index] {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => depth = depth.saturating_sub(1),
            b'=' if depth == 0 && source.get(index + 1) != Some(&b'>') => {
                let declaration_end = trim_end(source, start, index);
                let mut default_start = index + 1;
                while default_start < end && source[default_start].is_ascii_whitespace() {
                    default_start += 1;
                }
                let mut default_end = end;
                while default_end > default_start
                    && (source[default_end - 1] == b';' || source[default_end - 1].is_ascii_whitespace())
                {
                    default_end -= 1;
                }
                return (declaration_end, Some((default_start, default_end)));
            }
            b';' if depth == 0 => return (index, None),
            _ => {}
        }
        index += 1;
    }

    (trim_end(source, start, end), None)
}

fn trim_end(source: &[u8], start: usize, mut end: usize) -> usize {
    while end > start && (source[end - 1] == b';' || source[end - 1].is_ascii_whitespace()) {
        end -= 1;
    }
    end
}

fn accessors_are_get_init(declaration: &[u8]) -> bool {
    let Some(open) = declaration.iter().position(|byte| *byte == b'{') else {
        return false;
    };
    let accessors = String::from_utf8_lossy(&declaration[open..]);
    let words: Vec<&str> =
        accessors.split(|character: char| !character.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();

    words == ["get", "init"]
}
