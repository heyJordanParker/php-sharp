//! PHP#'s views, spec section 33.
//!
//! A `.sharphtml` file is markup, then one optional `@code { }` block of class members, and it lowers to a PHP#
//! class named for the file.
//!
//! [`lower`] reads the file's bytes and writes the PHP# source of that class, [`Lowered::text`], which the parser reads
//! in place of the file's own bytes. Each byte of that source is a copy of a byte of the file, or text the lowering
//! wrote at a place of the file, so [`Lowered::source_offset`] gives the file's offset of any offset of the source, and
//! every error the compiler finds in the lowered class points at the line and column of the `.sharphtml` file.

use crate::keywords::SHARP_KEYWORDS;

use self::elements::Attribute;
use self::elements::attribute_kind;
use self::elements::attributes_of;
use self::elements::element;

mod browser;
mod elements;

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
    /// What the browser goes on with, or none for a view that is done once it is sent.
    pub island: Option<Island>,
    /// Whether `sharp build` writes the page once.
    pub prerender: bool,
}

/// A view that does something in the browser.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Island {
    /// The full name of the view's class, as `App.Shop.Counter`.
    pub view: String,
    /// Whether the browser can start at the view. One that requires a function can't, since no page sends a function.
    pub starts: bool,
}

impl Lowered {
    /// The offset in the file of `generated`, an offset in the lowered source. `end` says the offset ends a span, which
    /// belongs to the run before it when the offset starts the next.
    #[must_use]
    pub fn source_offset(&self, generated: u32, end: bool) -> u32 {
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

/// Lowers the markup of a file named `class_name`, in `namespace`, to a PHP# class.
#[must_use]
pub fn lower(source: &[u8], class_name: &str, namespace: Option<&str>) -> Lowered {
    lower_to(source, class_name, namespace, false)
}

/// Lowers the markup to the class that draws the view in the browser.
///
/// Its `draw` gives each part of the page that can
/// change a function of its own, which runs again alone when a `State` it read changes. [`lower`]'s class renders the
/// same page whole, and the project is checked with that one.
#[must_use]
pub fn lower_for_browser(source: &[u8], class_name: &str, namespace: Option<&str>) -> Lowered {
    lower_to(source, class_name, namespace, true)
}

fn lower_to(source: &[u8], class_name: &str, namespace: Option<&str>, browser: bool) -> Lowered {
    let mut parser = Parser { source, position: 0, block_depth: 0, problems: Vec::new() };
    let nodes = parser.nodes(&mut Vec::new());
    let mut emitter = Emitter {
        source,
        text: Vec::new(),
        segments: Vec::new(),
        errors: Vec::new(),
        lists: 0,
        flags: Flags { ssr: true, csr: true, prerender: false },
        browser,
        rows: Vec::new(),
        reads_parameters: false,
        bare: false,
        names_page: false,
        island: None,
        code: None,
    };

    emitter.file(class_name, namespace, &nodes, &parser.problems);

    Lowered {
        text: emitter.text,
        segments: emitter.segments,
        errors: emitter.errors,
        island: emitter.island,
        prerender: emitter.flags.prerender,
    }
}

type Range = (usize, usize);

/// A part of the markup.
#[derive(Debug)]
enum Node {
    /// Text that prints as it is.
    Text(Range),
    /// `@expr`, the expression.
    Expression(Range),
    /// `@if`, with each of its conditions and the block each one chooses, then the block of the `else`.
    If { at: usize, branches: Vec<(Range, Vec<Node>)>, otherwise: Option<Vec<Node>> },
    /// `@for`, with the text between its parentheses.
    For { at: usize, header: Range, body: Vec<Node> },
    /// `@match`, with its subject and each arm's pattern and block.
    Match { at: usize, subject: Range, arms: Vec<(Range, Vec<Node>)> },
    /// `@await`, the name it gives the value and whether the name is a `State` of it, the call it waits for, and what shows
    /// once the value is there, until then, and when the call throws.
    Await { at: usize, name: Range, state: bool, call: Range, loaded: Vec<Node>, loading: Vec<Node>, failed: Failed },
    /// A tag, an HTML element or, when its name starts with a capital letter, a component.
    Element(Element),
    /// The `@code { }` block, its members.
    Code(Range),
    /// `@import Name.Space;`, the name it imports.
    Import(Range),
    /// A mistake in the structure, at the place of `at`.
    Problem { at: usize, message: String },
}

impl Node {
    /// The place of a part that prints, none for a mistake, which prints nothing.
    fn at(&self) -> Option<usize> {
        match self {
            Self::Text((start, _))
            | Self::Expression((start, _))
            | Self::Code((start, _))
            | Self::Import((start, _)) => Some(*start),
            Self::If { at, .. } | Self::For { at, .. } | Self::Match { at, .. } | Self::Await { at, .. } => Some(*at),
            Self::Element(element) => Some(element.at),
            Self::Problem { .. } => None,
        }
    }
}

/// The `catch` of an `@await`: the parameter it names the exception by, when it names it, and its block.
type Failed = (Option<Range>, Vec<Node>);

#[derive(Debug)]
struct Element {
    at: usize,
    name: Range,
    attributes: Vec<Attr>,
    children: Vec<Node>,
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
                nodes.push(Node::Text((text_start, before)));
            }
            nodes.extend(found);
            text_start = self.position;
        }

        if text_start < self.position {
            nodes.push(Node::Text((text_start, self.position)));
        }

        nodes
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
            return Some(vec![Node::Text((at, at + 1))]);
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

        if self.peek(1) == Some(b'`') {
            let end = self.template_end(at + 1)?;
            self.position = end;
            return Some(vec![Node::Expression((at + 1, end))]);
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
                b'"' | b'\'' => index = self.string_end(index)?,
                b'`' => index = self.template_end(index)? - 1,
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

    /// The offset after the template text that starts at `open`, whose `${…}` may hold strings and templates of their own.
    fn template_end(&self, open: usize) -> Option<usize> {
        let mut index = open + 1;

        while let Some(byte) = self.source.get(index).copied() {
            match byte {
                b'\\' => index += 2,
                b'`' => return Some(index + 1),
                b'$' if self.source.get(index + 1) == Some(&b'{') => index = self.balanced(index + 1)? + 1,
                _ => index += 1,
            }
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

    /// `@await (let orders = call) { … } loading { … } catch (Throwable e) { … }`.
    fn await_block(&mut self, at: usize, word_end: usize, open: &mut Vec<Vec<u8>>) -> Option<Node> {
        self.position = word_end;
        let header = self.parenthesized(at, "await")?;
        let Some((state, name, call)) = awaited(self.source, header) else {
            self.problems.push((at, AWAIT_FORM.into()));
            return None;
        };
        let loaded = self.block(at, "await", open)?;
        let (mut loading, mut failed) = (None, None);

        while loading.is_none() || failed.is_none() {
            let after_block = self.position;
            self.skip_whitespace();
            let word = (self.position, self.name_end(self.position));
            match &self.source[word.0..word.1] {
                b"loading" if loading.is_none() => {
                    self.position = word.1;
                    loading = Some(self.block(at, "await", open)?);
                }
                b"catch" if failed.is_none() => {
                    self.position = word.1;
                    self.skip_whitespace();
                    let exception =
                        if self.peek(0) == Some(b'(') { Some(self.parenthesized(at, "await")?) } else { None };
                    failed = Some((exception, self.block(at, "await", open)?));
                }
                _ => {
                    self.position = after_block;
                    break;
                }
            }
        }

        let (Some(loading), Some(failed)) = (loading, failed) else {
            self.problems.push((at, AWAIT_FORM.into()));
            return None;
        };

        Some(Node::Await { at, name, state, call, loaded, loading, failed })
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
            return Some(vec![Node::Text((at, end))]);
        }
        if self.peek(1) == Some(b'!') {
            let end = find(self.source, at, b">").map_or(self.source.len(), |end| end + 1);
            self.position = end;
            return Some(vec![Node::Text((at, end))]);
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

        let name = (name_start, name_end);
        let written = self.source[name_start..name_end].to_vec();
        let shown = String::from_utf8_lossy(&written).into_owned();
        let mut element = Element { at, name, attributes, children: Vec::new() };

        if !closed {
            self.problems.push((at, format!("The tag `<{shown}` is never closed by a `>`.")));
            return Some(vec![Node::Element(element)]);
        }

        let component = written.first().is_some_and(u8::is_ascii_uppercase);
        if self_closing || (!component && element_is_void(&written)) {
            return Some(vec![Node::Element(element)]);
        }

        open.push(written.clone());
        if !component && (written == b"script" || written == b"style") {
            let end = find_closing(self.source, self.position, &written).unwrap_or(self.source.len());
            element.children.push(Node::Text((self.position, end)));
            self.position = end;
        } else {
            element.children = self.nodes(open);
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
                let end = self.template_end(begin).unwrap_or(self.source.len());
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

const AWAIT_FORM: &str = "`@await` shows a call's value, what stands there until it comes, and what stands there when the call throws: write `@await (const order = this.load()) { … } loading { … } catch { … }`, or `let order` for a `State` of it.";

/// The parts of `let orders = call`: whether the name is a `State` of the value, as `let` says, the name and the call.
fn awaited(source: &[u8], header: Range) -> Option<(bool, Range, Range)> {
    let mut start = header.0;
    while source.get(start).is_some_and(u8::is_ascii_whitespace) {
        start += 1;
    }
    let state = source[start..header.1].starts_with(b"let ");
    if !state && !source[start..header.1].starts_with(b"const ") {
        return None;
    }
    start += if state { 4 } else { 6 };
    let equals = start + source[start..header.1].iter().position(|byte| *byte == b'=')?;
    let name = source[start..equals].trim_ascii();
    if name.is_empty() || !is_name_start(name[0]) || !name.iter().all(|byte| is_name_part(*byte)) {
        return None;
    }

    Some((state, (start, equals), (equals + 1, header.1)))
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
    text: Vec<u8>,
    segments: Vec<Segment>,
    errors: Vec<LoweringError>,
    lists: usize,
    flags: Flags,
    /// Whether the class draws the view in the browser, as [`lower_for_browser`] has it.
    browser: bool,
    /// The loops the part written now is in, in the browser.
    rows: Vec<browser::Row>,
    /// Whether the class has parameters, which a part of the page in the browser says it reads.
    reads_parameters: bool,
    /// Whether an attribute is written as one value, and not as one of a list's.
    bare: bool,
    /// Whether the markup names `dom`, the page's own, which a page the server never draws may.
    names_page: bool,
    island: Option<Island>,
    /// The `@code` block.
    code: Option<Range>,
}

/// What a lowered view imports, each under a name of its own where a project could have a class of the library's name.
const IMPORTS: &[(&str, &str)] = &[
    ("Sharp.Net.Url", "Url"),
    ("Sharp.Text.Component", "Component"),
    ("Sharp.Text.Html", "Html"),
    ("Sharp.Text.View", "View"),
    ("Sharp.Encoding.Json", "ViewJson"),
    ("Sharp.Web.ElementAttribute", "ViewAttribute"),
    ("Sharp.Web.Await", "ViewAwait"),
    ("Sharp.Web.Element", "ViewElement"),
    ("Sharp.Web.Empty", "ViewEmpty"),
    ("Sharp.Web.Fragment", "ViewFragment"),
    ("Sharp.Web.Node", "ViewNode"),
    ("Sharp.Web.Text", "ViewText"),
];

/// What the class of a view in the browser imports beside them.
const BROWSER_IMPORTS: &[(&str, &str)] =
    &[("Sharp.Web.Branch", "ViewBranch"), ("Sharp.Web.PagePart", "ViewPart"), ("Sharp.Web.Signal", "ViewSignal")];

/// The names of `Sharp.Web` a view writes with no import, each imported where the file writes it.
const NAMES: &[&str] = &["Computed", "DomElement", "DomEvent", "State"];

/// What a page's `const bool` members say of where it runs, each on by default but `prerender`.
struct Flags {
    ssr: bool,
    csr: bool,
    prerender: bool,
}

impl Flags {
    /// The flag `member` sets, as `public const bool ssr = false;` does.
    fn named_by(&mut self, member: &[u8]) -> Option<(&mut bool, bool)> {
        let text = String::from_utf8_lossy(member);
        let words: Vec<&str> = text.trim_end_matches(';').split_whitespace().collect();
        let [.., "public", "const", "bool", name, "=", value @ ("true" | "false")] = words[..] else {
            return None;
        };
        let flag = match name {
            "ssr" => &mut self.ssr,
            "csr" => &mut self.csr,
            "prerender" => &mut self.prerender,
            _ => return None,
        };

        Some((flag, value == "true"))
    }
}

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
        let imports: Vec<&[u8]> = nodes
            .iter()
            .filter_map(|node| match node {
                Node::Import((start, end)) => Some(self.source[*start..*end].trim_ascii()),
                _ => None,
            })
            .map(|import| import.rsplit(|byte| matches!(byte, b'.' | b' ')).next().unwrap_or(import))
            .collect();
        for name in NAMES {
            if !imports.contains(&name.as_bytes()) && writes_name(self.source, name.as_bytes()) {
                self.scaffold(0, &format!("import Sharp.Web.{name};\n"));
            }
        }
        for (class, name) in IMPORTS.iter().chain(if self.browser { BROWSER_IMPORTS } else { &[] }) {
            let imported = imports.contains(&name.as_bytes());
            if class.ends_with(&format!(".{name}")) {
                if !imported {
                    self.scaffold(0, &format!("import {class};\n"));
                }
            } else {
                self.scaffold(0, &format!("import {class} as {name};\n"));
            }
        }
        for node in nodes {
            if let Node::Import((start, end)) = node {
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
        self.code = code;
        let mut parameters = Vec::new();
        let mut mounts = false;
        if let Some((start, end)) = code {
            self.members(start, end, &mut parameters);
            mounts = writes_name(&self.source[start..end], b"onMount");
            if mounts && !self.flags.csr {
                self.error(start, NO_CLIENT.replace("{name}", "onMount"));
            }
            if self.flags.prerender
                && let Some(parameter) = parameters.first()
            {
                let (from, to) = parameter_name(self.source, parameter);
                let name = String::from_utf8_lossy(&self.source[from..to]).into_owned();
                self.error(from, ONE_PAGE.replace("{name}", &name));
            }
        }
        let (start, end) = code.unwrap_or_default();
        let markup = [&self.source[..start], &self.source[end..]];
        self.names_page = !self.flags.ssr && markup.iter().any(|part| writes_name(part, b"dom"));
        let mut passed = Vec::new();
        passed_elements(self.source, nodes, &mut passed);
        self.constructor(class_name, &parameters, &passed);
        let changes = code.is_some_and(|(start, end)| {
            [&b"State"[..], b"Computed"].iter().any(|name| writes_name(&self.source[start..end], name))
        });
        if changes || mounts || !self.flags.ssr || reacts(self.source, nodes) {
            let starts = !parameters.iter().any(|parameter| {
                parameter.default.is_none()
                    && self.reads(parameter)
                    && self.parameter_type(parameter).contains("Function<")
            });
            let prefix = namespace.filter(|namespace| !namespace.is_empty()).map(|namespace| format!("{namespace}."));
            let view = format!("{}{class_name}", prefix.unwrap_or_default());
            self.island = Some(Island { view, starts });
        }

        if self.browser {
            self.draw(class_name, nodes, &parameters, mounts, !passed.is_empty());
            if self.island.as_ref().is_some_and(|island| island.starts) {
                self.from(class_name, &parameters, !passed.is_empty());
            }
            self.scaffold(0, "}\n");
            return;
        }
        if self.island.is_some() {
            self.props(&parameters, !passed.is_empty());
        }

        // A page with `ssr = false` runs in the browser alone, so its markup stands in a method the server never calls.
        self.scaffold(0, "\n    public ViewNode render() => ");
        let island = self.island.as_ref().map(|island| island.view.clone());
        if let Some(view) = &island {
            self.scaffold(0, &format!("ViewFragment.island(\"{view}\", "));
            if !self.flags.ssr {
                self.scaffold(0, "new ViewEmpty()");
                self.island_end(nodes, &parameters);
                let takes = if self.names_page { "Dom dom" } else { "" };
                self.scaffold(0, &format!(";\n\n    public ViewNode draw({takes}) => "));
            }
        }
        if mounts {
            self.scaffold(0, "ViewFragment.mounted(");
        }
        self.nodes(0, nodes);
        if mounts {
            let mount = self.mount();
            self.scaffold(0, &format!(", {mount})"));
        }
        if island.is_some() && self.flags.ssr {
            self.island_end(nodes, &parameters);
        }
        self.scaffold(0, ";\n}\n");
    }

    /// Whether the view reads the parameter.
    fn reads(&self, parameter: &Parameter) -> bool {
        let (start, end) = parameter_name(self.source, parameter);

        reads_member(self.source, &self.source[start..end])
    }

    /// The type of the parameter, as the file writes it.
    fn parameter_type(&self, parameter: &Parameter) -> String {
        let declaration = &self.source[parameter.declaration.0..parameter_name(self.source, parameter).0];
        let declaration = String::from_utf8_lossy(declaration).trim().to_owned();
        let visibilities = ["public ", "internal ", "protected ", "private "];
        let stripped = visibilities.iter().find_map(|visibility| declaration.strip_prefix(visibility));

        stripped.map_or_else(|| declaration.clone(), |kind| kind.trim().to_owned())
    }

    /// The parameters the view reads, each with its name and its type.
    fn read_parameters(&self, parameters: &[Parameter]) -> Vec<(usize, String, String)> {
        parameters
            .iter()
            .filter(|parameter| self.reads(parameter))
            .map(|parameter| {
                let (start, end) = parameter_name(self.source, parameter);
                let name = String::from_utf8_lossy(&self.source[start..end]).into_owned();

                (parameter.declaration.0, name, self.parameter_type(parameter))
            })
            .collect()
    }

    /// The method that gives what the view was given, each value as one line of JSON, for the browser to start from. A
    /// value the view never reads is not sent.
    fn props(&mut self, parameters: &[Parameter], passes: bool) {
        self.scaffold(0, "\n    private List<string> props() => [\n");
        for (at, name, kind) in self.read_parameters(parameters) {
            let line = match kind.as_str() {
                "Html" => "\"1\"".to_owned(),
                "Html?" => format!("this.{name} is null ? \"\" : \"1\""),
                kind if kind.contains("Function<") => format!("ViewFragment.unsent(\"{name}\", this.{name})"),
                kind if held(kind).is_some() => format!("ViewJson.encode(this.{name}.value)"),
                _ => format!("ViewJson.encode(this.{name})"),
            };
            self.scaffold(at, &format!("        {line},\n"));
        }
        if passes {
            self.scaffold(0, "        ViewJson.encode(ViewAttribute.sent(this.attributes)),\n");
        }
        self.scaffold(0, "    ];\n");
    }

    /// The static method of the browser's class that makes the view from the lines of [`Self::props`].
    fn from(&mut self, class_name: &str, parameters: &[Parameter], passes: bool) {
        let signature = format!("public static {class_name} from(string island, List<string> props)");
        self.scaffold(0, &format!("\n    {signature} => new {class_name}(\n"));
        let parameters = self.read_parameters(parameters);
        let mut content = 0;
        for (line, (at, name, kind)) in parameters.iter().enumerate() {
            let mark = if is_keyword(name.as_bytes()) { "@" } else { "" };
            let value = match kind.as_str() {
                "Html" => format!("Html.sent(island, {content})"),
                "Html?" => format!("props[{line}] == \"\" ? null : Html.sent(island, {content})"),
                kind if kind.contains("Function<") => continue,
                kind => match held(kind) {
                    Some(value) => format!("State.of(ViewJson.parse<{value}>(props[{line}]).unwrap())"),
                    None => format!("ViewJson.parse<{kind}>(props[{line}]).unwrap()"),
                },
            };
            content += usize::from(matches!(kind.as_str(), "Html" | "Html?"));
            self.scaffold(*at, &format!("        {mark}{name}: {value},\n"));
        }
        if passes {
            let line = parameters.len();
            let value = format!("ViewAttribute.received(ViewJson.parse<Map<string, string?>>(props[{line}]).unwrap())");
            self.scaffold(0, &format!("        attributes: {value},\n"));
        }
        self.scaffold(0, "    );\n");
    }

    /// The rest of the call that gives an island: what the view was given, the markup among it, and whether the view
    /// draws the page from its `<html>` on.
    fn island_end(&mut self, nodes: &[Node], parameters: &[Parameter]) {
        let contents: Vec<String> = self
            .read_parameters(parameters)
            .iter()
            .filter_map(|(_, name, kind)| match kind.as_str() {
                "Html" => Some(format!("this.{name}")),
                "Html?" => Some(format!("this.{name} ?? new Html(new ViewEmpty())")),
                _ => None,
            })
            .collect();
        let whole = nodes.iter().any(
            |node| matches!(node, Node::Element(element) if self.source[element.name.0..element.name.1] == *b"html"),
        );
        self.scaffold(0, &format!(", this.props, [{}], {whole})", contents.join(", ")));
    }

    /// Copies the members of the `@code` block, and sets aside each `[Parameter]` property for the constructor, and each
    /// constant that says where the page runs.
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
            } else if let Some((flag, value)) = self.flags.named_by(&self.source[index..member_end]) {
                *flag = value;
            } else {
                self.scaffold(index, "    ");
                self.copy(index, member_end);
                self.scaffold(member_end, "\n");
            }

            index = member_end;
        }
    }

    /// A parameter as the constructor declares it: its property, whose name takes an `@` where it is a keyword.
    fn parameter(&mut self, parameter: &Parameter) {
        let (start, end) = parameter.declaration;
        let name = parameter_name(self.source, parameter);
        let accessors = if self.browser { name.1 } else { end };
        // Nothing sends the browser what the view never reads, and a view that draws this one may still give it.
        if self.browser && !self.reads(parameter) {
            self.scaffold(start, "public Any? ");
        } else {
            self.copy(start, name.0);
        }
        if is_keyword(&self.source[name.0..name.1]) {
            self.scaffold(name.0, "@");
        }
        self.copy(name.0, accessors);
        // The browser keeps a view's object while what it was given changes, so there the view may set it again.
        if self.browser {
            self.scaffold(accessors, " { get; private set; }");
        }
    }

    /// The constructor that takes each parameter, and, where an element of the view takes `@attributes`, each attribute of
    /// that element the view has no parameter for.
    fn constructor(&mut self, class_name: &str, parameters: &[Parameter], passed: &[String]) {
        let anchor = match parameters.first() {
            Some(first) => first.declaration.0,
            None if passed.is_empty() => return,
            None => 0,
        };

        if !passed.is_empty() {
            self.scaffold(anchor, "\n    private List<ViewAttribute> attributes;\n");
        }
        self.scaffold(anchor, &format!("\n    public {class_name}(\n"));
        let (optional, required): (Vec<&Parameter>, Vec<&Parameter>) = parameters
            .iter()
            .partition(|parameter| parameter.default.is_some() || (self.browser && !self.reads(parameter)));

        for parameter in required.into_iter().chain(optional) {
            self.scaffold(parameter.declaration.0, "        ");
            self.parameter(parameter);
            if self.browser && !self.reads(parameter) {
                self.scaffold(parameter.declaration.1, " = null");
            } else if let Some((start, end)) = parameter.default {
                self.scaffold(start, " = ");
                self.copy(start, end);
            }
            self.scaffold(parameter.declaration.1, ",\n");
        }

        if passed.is_empty() {
            self.scaffold(anchor, "    ) {}\n");
            return;
        }

        let declared: Vec<String> = parameters
            .iter()
            .map(|parameter| parameter_name(self.source, parameter))
            .map(|(start, end)| String::from_utf8_lossy(&self.source[start..end]).into_owned())
            .collect();
        let mut taken: Vec<(&str, Attribute)> = passed
            .iter()
            .flat_map(|element| attributes_of(element))
            .filter(|(name, _)| !name.contains('-') && !declared.iter().any(|declared| declared == name))
            .collect();
        taken.sort_unstable_by_key(|(name, _)| *name);
        taken.dedup_by_key(|(name, _)| *name);

        self.scaffold(anchor, "        List<ViewAttribute> attributes = [],\n");
        for (name, kind) in &taken {
            let kind = match kind {
                Attribute::Flag => "bool?",
                Attribute::Url => "Url?",
                Attribute::Text => "(string|int|float)?",
            };
            let mark = if is_keyword(name.as_bytes()) { "@" } else { "" };
            self.scaffold(anchor, &format!("        {kind} {mark}{name} = null,\n"));
        }
        self.scaffold(anchor, "    ) {\n        List<ViewAttribute> passed = attributes;\n");
        for (name, kind) in &taken {
            let mark = if is_keyword(name.as_bytes()) { "@" } else { "" };
            let (test, method) = match kind {
                Attribute::Flag => ("bool", "flag"),
                Attribute::Url => ("Url", "url"),
                Attribute::Text => ("string|int|float", "of"),
            };
            self.scaffold(
                anchor,
                &format!(
                    "        if ({mark}{name} is {test} given) {{ passed.add(ViewAttribute.{method}(\"{name}\", given)); }}\n"
                ),
            );
        }
        self.scaffold(anchor, "        this.attributes = passed;\n    }\n");
    }

    /// The one expression that gives `nodes`, the block of `at`.
    fn nodes(&mut self, at: usize, nodes: &[Node]) {
        let mut problems = nodes.iter().filter(|node| matches!(node, Node::Problem { .. }));
        let prints = |node: &&Node| !matches!(node, Node::Code(_) | Node::Import(_) | Node::Problem { .. });
        let mut printed = nodes.iter().filter(prints);

        match (printed.next(), printed.next(), problems.next()) {
            (None, _, None) => self.scaffold(at, "new ViewEmpty()"),
            (Some(node), None, None) => self.node(node),
            _ => {
                self.scaffold(at, "new ViewFragment([\n");
                self.list(nodes);
                self.scaffold(at, "])");
            }
        }
    }

    /// The elements of a list of `nodes`, with the text that stands beside text as one.
    fn list(&mut self, nodes: &[Node]) {
        let mut text: Option<(usize, Vec<u8>)> = None;

        for node in nodes {
            if let Node::Text((start, end)) = node {
                text.get_or_insert_with(|| (*start, Vec::new())).1.extend_from_slice(&self.source[*start..*end]);
                continue;
            }
            if matches!(node, Node::Code(_) | Node::Import(_)) {
                continue;
            }
            if let Some((at, text)) = text.take() {
                self.literal(at, &text);
                self.scaffold(at, ",\n");
            }
            self.node(node);
            if let Some(at) = node.at() {
                self.scaffold(at, ",\n");
            }
        }

        if let Some((at, text)) = text {
            self.literal(at, &text);
            self.scaffold(at, ",\n");
        }
    }

    /// Text the file writes, which prints as it stands.
    fn literal(&mut self, at: usize, text: &[u8]) {
        self.scaffold(at, &format!("ViewText.raw(\"{}\")", escape(text)));
    }

    fn node(&mut self, node: &Node) {
        match node {
            Node::Text((start, end)) => {
                let text = self.source[*start..*end].to_vec();
                self.literal(*start, &text);
            }
            Node::Expression((start, end)) => {
                self.scaffold(*start, "ViewText.of(");
                self.copy(*start, *end);
                self.scaffold(*end, ")");
            }
            Node::If { at, branches, otherwise } => {
                self.scaffold(*at, "ViewFragment.block(");
                for ((start, end), body) in branches {
                    self.scaffold(*at, "(");
                    self.copy(*start, *end);
                    self.scaffold(*end, " ? ");
                    self.nodes(*at, body);
                    self.scaffold(*at, " : ");
                }
                match otherwise {
                    Some(body) => self.nodes(*at, body),
                    None => self.scaffold(*at, "new ViewEmpty()"),
                }
                self.scaffold(*at, &")".repeat(branches.len() + 1));
            }
            Node::For { at, header, body } => self.each(*at, *header, body),
            Node::Match { at, subject, arms } => {
                self.scaffold(*at, "ViewFragment.block(match (");
                self.copy(subject.0, subject.1);
                self.scaffold(subject.1, ") {\n");
                for ((start, end), body) in arms {
                    self.copy(*start, *end);
                    self.scaffold(*end, " => ");
                    self.nodes(*end, body);
                    self.scaffold(*end, ",\n");
                }
                self.scaffold(*at, "})");
            }
            Node::Await { at, name, state, call, loaded, loading, failed: (exception, failed) } => {
                let (method, page) = (if *state { "state" } else { "value" }, self.page());
                self.scaffold(*at, &format!("ViewAwait.{method}({page} => "));
                self.copy(call.0, call.1);
                self.scaffold(*at, ", ");
                self.nodes(*at, loading);
                self.scaffold(*at, ", (");
                self.copy(name.0, name.1);
                self.scaffold(*at, ") => ");
                self.nodes(*at, loaded);
                self.scaffold(*at, ", (");
                match exception {
                    Some((start, end)) => self.copy(*start, *end),
                    None => self.scaffold(*at, "Throwable thrown"),
                }
                self.scaffold(*at, ") => ");
                self.nodes(*at, failed);
                self.scaffold(*at, ")");
            }
            Node::Element(element) => self.element(element),
            Node::Code(_) | Node::Import(_) => {}
            Node::Problem { at, message } => self.error(*at, message.clone()),
        }
    }

    /// The nodes of a `@for`: one for each value of `const name of values`, or those any other loop of PHP# gives.
    fn each(&mut self, at: usize, header: Range, body: &[Node]) {
        if let Some((name, values)) = named_loop(self.source, header) {
            self.scaffold(at, "ViewFragment.each(");
            self.copy(values.0, values.1);
            self.scaffold(at, ", (");
            self.copy(name.0, name.1);
            self.scaffold(at, ") => ");
            let row = row_element(self.source, body);
            match row {
                Some(node) => self.node(node),
                None => self.nodes(at, body),
            }
            self.scaffold(at, if row.is_some() { ", true)" } else { ", false)" });
            return;
        }

        self.lists += 1;
        let list = format!("nodes{}", self.lists);
        self.scaffold(at, &format!("(() => {{\nList<ViewNode> {list} = [];\nfor ("));
        self.copy(header.0, header.1);
        self.scaffold(header.1, &format!(") {{\n{list}.add("));
        let row = row_element(self.source, body).filter(|_| is_destructured(self.source, header));
        match row {
            Some(node) => self.node(node),
            None => self.nodes(at, body),
        }
        self.scaffold(at, &format!(");\n}}\nreturn ViewFragment.rows({list}, {});\n}})()", row.is_some()));
    }

    fn element(&mut self, element: &Element) {
        let name = String::from_utf8_lossy(&self.source[element.name.0..element.name.1]).into_owned();

        if name.chars().next().is_some_and(|first| first.is_ascii_uppercase()) {
            self.component(element, &name);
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

        self.scaffold(element.at, &format!("new ViewElement(\"{name}\", ["));
        for attribute in &element.attributes {
            self.html_attribute(&name, attribute);
        }
        self.scaffold(element.at, "], [");
        if !known.is_some_and(|known| known.void) {
            self.list(&element.children);
        }
        self.scaffold(element.at, "]");
        self.key(element);
        self.scaffold(element.at, ")");
    }

    /// The key a `@key` gives the element, as the last argument of its node.
    fn key(&mut self, element: &Element) {
        let key =
            element.attributes.iter().find(|attribute| self.source[attribute.name.0..attribute.name.1] == *b"@key");
        let Some(attribute) = key else {
            return;
        };
        let Value::Expression((start, end)) = attribute.value else {
            self.error(
                attribute.name.0,
                "`@key` takes the value that tells this row from the others, as `@key=@order.id`.".into(),
            );
            return;
        };
        self.scaffold(start, ", ViewElement.keyOf(");
        self.copy(start, end);
        self.scaffold(end, ")");
    }

    /// Writes what the directive `name` of a tag gives its element: what the browser runs, or the attributes a component
    /// was given and has no parameter for.
    fn directive(&mut self, name: &str, attribute: &Attr) {
        let at = attribute.name.0;
        let before = match name {
            "@key" => return,
            "@attributes" => {
                if matches!(attribute.value, Value::None) {
                    self.scaffold(at, "...this.attributes, ");
                } else {
                    self.error(at, "`@attributes` stands alone: it gives the element what the component was given and has no parameter for.".into());
                }
                return;
            }
            "@bind" => {
                let held = match attribute.value {
                    Value::Expression(range) => self.declared_type(range),
                    _ => String::new(),
                };
                let method = match held.as_str() {
                    "State<bool>" => "bindFlag",
                    "State<int>" => "bindNumber",
                    _ => "bind",
                };

                format!("{}ViewAttribute.{method}(", if self.bare { "" } else { "..." })
            }
            "@attach" => "ViewAttribute.attach(".to_owned(),
            _ => match name.strip_prefix("@on").filter(|event| !event.is_empty()) {
                Some(event) => {
                    let (takes, waits) = match attribute.value {
                        Value::Expression(range) => self.shape(range),
                        _ => (false, false),
                    };
                    let method = match (takes, waits) {
                        (false, false) => "on",
                        (true, false) => "onEvent",
                        (false, true) => "onAsync",
                        (true, true) => "onEventAsync",
                    };

                    format!("ViewAttribute.{method}(\"{event}\", ")
                }
                None => {
                    self.error(
                        at,
                        format!("`{name}` is no directive: write `@on` and an event, as `@onclick`, or `@bind`, `@key`, `@attach` or `@attributes`."),
                    );
                    return;
                }
            },
        };
        if !self.flags.csr {
            self.error(at, NO_CLIENT.replace("{name}", name));
            return;
        }
        let Value::Expression((start, end)) = attribute.value else {
            self.error(at, format!("`{name}` takes a value of the view, as `{name}=@this.name`."));
            return;
        };
        self.scaffold(at, &before);
        self.copy(start, end);
        self.scaffold(end, &format!("){}", self.separator()));
    }

    /// Whether the function the file writes at `range` takes a value, and whether it is `async`. A name is that of a
    /// method or a property of the view, and one of another class takes nothing and waits for nothing.
    fn shape(&self, range: Range) -> (bool, bool) {
        let mut text = self.source[range.0..range.1].trim_ascii();
        while text.first() == Some(&b'(') && text.last() == Some(&b')') && find(text, 0, b"=>").is_some() {
            let inner = Parser { source: text, position: 0, block_depth: 0, problems: Vec::new() };
            if inner.balanced(0) != Some(text.len() - 1) {
                break;
            }
            text = text[1..text.len() - 1].trim_ascii();
        }
        if find(text, 0, b"=>").is_some() {
            let waits = text.strip_prefix(b"async").filter(|rest| !rest.first().copied().is_some_and(is_name_part));
            let lambda = waits.unwrap_or(text).trim_ascii_start();
            let empty = lambda.strip_prefix(b"(").is_some_and(|rest| rest.trim_ascii_start().starts_with(b")"));

            let body = find(text, 0, b"=>").map_or(&[][..], |arrow| text[arrow + 2..].trim_ascii_start());
            let called = body.strip_prefix(b"this.").and_then(|call| Some(&call[..find(call, 0, b"(")?]));

            return (!empty, waits.is_some() || called.is_some_and(|name| self.member_shape(name).1));
        }
        text.strip_prefix(b"this.").map_or((false, false), |name| self.member_shape(name))
    }

    /// The `State` type the view declares the value at `range` with, where it is the view's own.
    fn declared_type(&self, range: Range) -> String {
        let text = self.source[range.0..range.1].trim_ascii();
        let (Some(name), Some((start, end))) = (text.strip_prefix(b"this."), self.code) else {
            return String::new();
        };
        let mut index = start;
        while index < end {
            let member_end = member_end(self.source, index, end).clamp(index + 1, end);
            let member = &self.source[index..member_end];
            index = member_end;
            if let Some(at) = declared_at(member, name) {
                let written = String::from_utf8_lossy(&member[..at]);

                return written.find("State<").map_or_else(String::new, |from| written[from..].trim_end().to_owned());
            }
        }

        String::new()
    }

    /// [`Self::shape`] of the view's own method or property `name`.
    fn member_shape(&self, name: &[u8]) -> (bool, bool) {
        let (mut index, end) = self.code.unwrap_or_default();
        while index < end {
            if self.source[index].is_ascii_whitespace() {
                index += 1;
                continue;
            }
            let member_end = member_end(self.source, index, end).clamp(index + 1, end);
            let member = &self.source[index..member_end];
            index = member_end;
            let Some(at) = declared_at(member, name) else {
                continue;
            };
            let (before, after) = (&member[..at], member[at + name.len()..].trim_ascii_start());
            let (gives, takes) = match after.strip_prefix(b"(") {
                Some(parameters) => (before, parameters),
                None => {
                    let Some(open) = find(before, 0, b"(") else {
                        return (false, false);
                    };

                    (&before[..open], &before[open + 1..])
                }
            };
            let waits = writes_name(gives, b"async") || writes_name(gives, b"Async");

            return (!takes.trim_ascii_start().starts_with(b")"), waits);
        }

        (false, false)
    }

    /// What a function that is given the page calls it. Code around it may already name it `dom`.
    const fn page(&self) -> &'static str {
        if self.names_page { "given" } else { "dom" }
    }

    /// `onMount` as the function the library calls, whatever it takes and gives.
    fn mount(&self) -> String {
        let (takes, waits) = self.member_shape(b"onMount");

        let page = self.page();
        let call = format!("this.onMount({})", if takes { page } else { "" });

        if waits { format!("{page} => {call}") } else { format!("async {page} => {call}") }
    }

    fn html_attribute(&mut self, element: &str, attribute: &Attr) {
        let name = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
        let at = attribute.name.0;

        if name.starts_with('@') {
            self.directive(&name, attribute);
            return;
        }

        let Some(kind) = attribute_kind(element, &name) else {
            self.error(
                at,
                format!(
                    "`<{element}>` has no attribute `{name}` in the HTML standard: write one it lists, or `data-{name}` for your own data."
                ),
            );
            return;
        };

        match (&attribute.value, kind) {
            (Value::None, _) => self.scaffold(at, &format!("ViewAttribute.raw(\"{name}\", \"\"){}", self.separator())),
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
                let value = escape(&self.source[*start..*end]);
                self.scaffold(at, &format!("ViewAttribute.raw(\"{name}\", \"{value}\"){}", self.separator()));
            }
            (Value::Expression((start, end)), kind) => {
                let method = match kind {
                    Attribute::Flag => "flag",
                    Attribute::Url => "url",
                    Attribute::Text => "of",
                };
                self.scaffold(at, &format!("ViewAttribute.{method}(\"{name}\", "));
                self.copy(*start, *end);
                self.scaffold(*end, &format!("){}", self.separator()));
            }
        }
    }

    /// What stands between an attribute and the next.
    fn separator(&self) -> &'static str {
        if self.bare { "" } else { ", " }
    }

    /// What a component's tag gives its constructor, each followed by a comma.
    fn arguments(&mut self, element: &Element) {
        let source = self.source;
        let named = |attribute: &Attr| &source[attribute.name.0..attribute.name.1];
        let (passed, arguments): (Vec<&Attr>, Vec<&Attr>) = element
            .attributes
            .iter()
            .partition(|attribute| named(attribute).iter().any(|byte| matches!(byte, b'@' | b'-')));
        for attribute in arguments {
            let argument = String::from_utf8_lossy(named(attribute)).into_owned();
            self.scaffold(attribute.name.0, &format!("{argument}: "));
            match &attribute.value {
                Value::None => self.scaffold(attribute.name.1, "true"),
                Value::Literal((start, end)) => {
                    let text = escape(&self.source[*start..*end]);
                    self.scaffold(*start, &format!("\"{text}\""));
                }
                Value::Expression((start, end)) => self.copy(*start, *end),
            }
            self.scaffold(attribute.name.1, ", ");
        }
        if passed.iter().any(|attribute| named(attribute) != b"@key") {
            self.scaffold(element.at, "attributes: [");
            for attribute in passed {
                self.html_attribute("", attribute);
            }
            self.scaffold(element.at, "], ");
        }
    }

    fn component(&mut self, element: &Element, name: &str) {
        let keyed =
            element.attributes.iter().any(|attribute| self.source[attribute.name.0..attribute.name.1] == *b"@key");
        self.scaffold(
            element.at,
            &format!("{}ViewFragment.component(new {name}(", if keyed { "new ViewFragment([" } else { "" }),
        );
        self.arguments(element);
        if !element.children.is_empty() {
            self.scaffold(element.at, "content: new Html(");
            self.nodes(element.at, &element.children);
            self.scaffold(element.at, "), ");
        }
        self.scaffold(element.at, "))");
        if keyed {
            self.scaffold(element.at, "]");
            self.key(element);
            self.scaffold(element.at, ")");
        }
    }
}

fn is_keyword(word: &[u8]) -> bool {
    SHARP_KEYWORDS.iter().any(|keyword| keyword.as_bytes() == word)
}

/// The place of a parameter's name, the last word before its accessors.
fn parameter_name(source: &[u8], parameter: &Parameter) -> Range {
    let (start, end) = parameter.declaration;
    let mut last = source[start..end].iter().position(|byte| *byte == b'{').map_or(end, |open| start + open);
    while last > start && source[last - 1].is_ascii_whitespace() {
        last -= 1;
    }
    let mut first = last;
    while first > start && is_name_part(source[first - 1]) {
        first -= 1;
    }

    (first, last)
}

/// The type of the value a `State` of the type `kind` holds.
fn held(kind: &str) -> Option<&str> {
    kind.strip_prefix("State<")?.strip_suffix('>')
}

/// Whether `source` reads the member `name` of `this`.
fn reads_member(source: &[u8], name: &[u8]) -> bool {
    let member = [b"this.", name].concat();
    let mut from = 0;
    while let Some(at) = find(source, from, &member) {
        from = at + member.len();
        if !source.get(from).is_some_and(|byte| is_name_part(*byte)) {
            return true;
        }
    }

    false
}

/// Whether one of `nodes`, or a node below one, does something in the browser: a handler, a bound value, an attached
/// function, an `@await`, or a function given to a component's `on…` parameter.
fn reacts(source: &[u8], nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Await { .. } => true,
        Node::If { branches, otherwise, .. } => {
            branches.iter().any(|(_, body)| reacts(source, body))
                || otherwise.as_ref().is_some_and(|body| reacts(source, body))
        }
        Node::For { body, .. } => reacts(source, body),
        Node::Match { arms, .. } => arms.iter().any(|(_, body)| reacts(source, body)),
        Node::Element(element) => {
            let component = source[element.name.0].is_ascii_uppercase();

            reacts(source, &element.children)
                || element.attributes.iter().any(|attribute| {
                    let name = &source[attribute.name.0..attribute.name.1];

                    matches!(name, b"@bind" | b"@attach")
                        || name.starts_with(b"@on")
                        || (component && name.starts_with(b"on") && name.get(2).is_some_and(u8::is_ascii_uppercase))
                })
        }
        _ => false,
    })
}

/// The names of the elements that take `@attributes`, in `nodes` and below.
fn passed_elements(source: &[u8], nodes: &[Node], found: &mut Vec<String>) {
    for node in nodes {
        match node {
            Node::If { branches, otherwise, .. } => {
                for (_, body) in branches {
                    passed_elements(source, body, found);
                }
                if let Some(body) = otherwise {
                    passed_elements(source, body, found);
                }
            }
            Node::For { body, .. } => passed_elements(source, body, found),
            Node::Match { arms, .. } => arms.iter().for_each(|(_, body)| passed_elements(source, body, found)),
            Node::Await { loaded, loading, failed, .. } => {
                for body in [loaded, loading, &failed.1] {
                    passed_elements(source, body, found);
                }
            }
            Node::Element(element) => {
                if element
                    .attributes
                    .iter()
                    .any(|attribute| source[attribute.name.0..attribute.name.1] == *b"@attributes")
                {
                    found.push(String::from_utf8_lossy(&source[element.name.0..element.name.1]).into_owned());
                }
                passed_elements(source, &element.children, found);
            }
            _ => {}
        }
    }
}

/// Whether `source` writes `name` as a word of its own.
fn writes_name(source: &[u8], name: &[u8]) -> bool {
    let mut from = 0;
    while let Some(at) = find(source, from, name) {
        let before = at.checked_sub(1).and_then(|before| source.get(before));
        if !before.is_some_and(|byte| is_name_part(*byte) || *byte == b'.')
            && !source.get(at + name.len()).is_some_and(|byte| is_name_part(*byte))
        {
            return true;
        }
        from = at + name.len();
    }
    false
}

/// Where the member declares `name`: where the name stands before its parameters, its accessors or its value.
fn declared_at(member: &[u8], name: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = find(member, from, name) {
        from = at + name.len();
        let alone = !at.checked_sub(1).is_some_and(|before| is_name_part(member[before]) || member[before] == b'.');
        let after = member[from..].trim_ascii_start().first();
        if alone && matches!(after, Some(b'(' | b'{' | b'=' | b';')) {
            return Some(at);
        }
    }

    None
}

/// The one HTML element each value of a loop shows as, when it is one a browser lays out with no regard to the space
/// beside it. Such an element marks its own place in the page, so that space goes.
fn row_element<'nodes>(source: &[u8], body: &'nodes [Node]) -> Option<&'nodes Node> {
    let mut printed = body
        .iter()
        .filter(|node| !matches!(node, Node::Text((start, end)) if source[*start..*end].trim_ascii().is_empty()));
    let (Some(node @ Node::Element(element)), None) = (printed.next(), printed.next()) else {
        return None;
    };
    let name = &source[element.name.0..element.name.1];

    ROWS.iter().any(|row| row.as_bytes() == name).then_some(node)
}

const ROWS: &[&str] = &[
    "article",
    "aside",
    "blockquote",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "menu",
    "nav",
    "ol",
    "option",
    "p",
    "pre",
    "section",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];

/// Whether a loop's header names the parts of each value, as `const [at, name] of names.entries()`.
fn is_destructured(source: &[u8], header: Range) -> bool {
    let text = source[header.0..header.1].trim_ascii_start();

    text.strip_prefix(b"const ")
        .or_else(|| text.strip_prefix(b"let "))
        .is_some_and(|rest| rest.trim_ascii_start().starts_with(b"["))
}

/// The name a loop's header gives each value, with its type when one is written, and the values: the parts of
/// `const order of this.orders`. Nothing for a header that names the parts of each value, or that counts.
fn named_loop(source: &[u8], header: Range) -> Option<(Range, Range)> {
    let text = &source[header.0..header.1];
    let of = text.windows(4).position(
        |window| matches!(window, [before, b'o', b'f', after] if before.is_ascii_whitespace() && !is_name_part(*after)),
    )?;
    let mut start = header.0 + text.iter().position(|byte| !byte.is_ascii_whitespace())?;
    let end = header.0 + of;
    for keyword in [b"const ".as_slice(), b"let "] {
        if source[start..end].starts_with(keyword) {
            start += keyword.len();
        }
    }
    let name = source[start..end].trim_ascii();
    if name.is_empty() || name.iter().any(|byte| matches!(byte, b'[' | b'(' | b'{' | b';' | b'=')) {
        return None;
    }

    Some(((start, end), (header.0 + of + 3, header.1)))
}

const ONE_PAGE: &str =
    "`prerender = true` has `sharp build` write this page once, so nothing gives it `{name}`: delete one of the two.";

const NO_CLIENT: &str = "`csr = false` sends this page with no code, so `{name}` never runs: delete one of the two.";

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
    let mut has_parameters = false;

    while index < limit {
        match source[index] {
            b'(' if depth == 0 => {
                has_parameters = true;
                depth += 1;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let mut after = index + 1;
                    while after < limit && source[after].is_ascii_whitespace() {
                        after += 1;
                    }
                    if has_parameters || source.get(after) != Some(&b'=') || source.get(after + 1) == Some(&b'>') {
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
