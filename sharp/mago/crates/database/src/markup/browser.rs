//! Lowers a view to the class that draws it in the browser.
//!
//! The server's class of a view writes its HTML. The browser's draws the same view, and draws it again after each
//! event: its one method names each place of the view that can change, and `Sharp.Web.Drawing` changes the ones whose
//! value is another than before. Each run of markup that is there whole or not at all is a block: the view, a branch of
//! an `@if`, a row of an `@for`. A block's HTML is one literal, in which a comment stands for each place that code
//! fills, and the nodes the code changes are numbered in the order the HTML holds them.

use super::Attr;
use super::Element;
use super::Emitter;
use super::Lowered;
use super::Node;
use super::Parameter;
use super::Parser;
use super::Range;
use super::Value;
use super::elements::Attribute;
use super::elements::attribute_kind;
use super::elements::element;
use super::escape;

const IMPORTS: &str =
    "import Sharp.Net.Url;\nimport Sharp.Text.Html;\nimport Sharp.Text.View;\nimport Sharp.Web.Drawing;\n";

/// The comments that stand for a text alone in its element, a text beside other nodes, and the end of a place another
/// block goes, as sharp/runtime/browser's page.js reads them.
const ALONE: &[u8] = b"<!--0-->";
const BESIDE: &[u8] = b"<!--1-->";
const PLACE: &[u8] = b"<!--2-->";

/// The elements in which a browser keeps no white space between the elements they hold.
const TIGHT: [&[u8]; 13] = [
    b"html",
    b"head",
    b"table",
    b"thead",
    b"tbody",
    b"tfoot",
    b"tr",
    b"colgroup",
    b"select",
    b"optgroup",
    b"datalist",
    b"ul",
    b"ol",
];

/// The elements whose white space shows.
const LOOSE: [&[u8]; 4] = [b"pre", b"textarea", b"script", b"style"];

/// What one place of a block does when it is drawn.
enum Step<'nodes> {
    Text {
        value: Range,
        cell: usize,
        node: usize,
    },
    Html {
        value: Range,
        cell: usize,
        node: usize,
    },
    Attribute {
        kind: Attribute,
        name: String,
        value: Range,
        cell: usize,
        node: usize,
    },
    Listen {
        event: String,
        value: Range,
        cell: usize,
        node: usize,
    },
    /// `@bind`: shows the value, and writes it at each change.
    Bind {
        value: Range,
        checked: bool,
        cell: usize,
        node: usize,
    },
    If {
        branches: &'nodes [(Range, Vec<Node>)],
        otherwise: Option<&'nodes [Node]>,
        at: usize,
        cell: usize,
        node: usize,
    },
    For {
        at: usize,
        header: Range,
        body: &'nodes [Node],
        cell: usize,
        node: usize,
    },
    Match {
        at: usize,
        subject: Range,
        arms: &'nodes [(Range, Vec<Node>)],
        cell: usize,
        node: usize,
    },
    Component {
        element: &'nodes Element,
        name: String,
        cell: usize,
        node: usize,
    },
    Problem {
        at: usize,
        message: String,
    },
}

#[derive(Default)]
struct Block<'nodes> {
    html: Vec<u8>,
    nodes: usize,
    cells: usize,
    steps: Vec<Step<'nodes>>,
}

impl Block<'_> {
    fn node(&mut self) -> usize {
        self.nodes += 1;

        self.nodes - 1
    }

    fn cell(&mut self) -> usize {
        self.cells += 1;

        self.cells - 1
    }

    /// Leaves a place for another block.
    fn place(&mut self) -> (usize, usize) {
        self.html.extend_from_slice(PLACE);

        (self.cell(), self.node())
    }
}

/// A node with its white space as the page holds it.
enum Child<'nodes> {
    Text(Vec<u8>),
    Node(&'nodes Node),
}

/// Lowers the markup of a file named `class_name`, in `namespace`, to the class that draws it in the browser.
#[must_use]
pub fn lower_for_browser(source: &[u8], class_name: &str, namespace: Option<&str>) -> Lowered {
    let mut parser = Parser { source, position: 0, block_depth: 0, problems: Vec::new() };
    let nodes = parser.nodes(&mut Vec::new());
    let mut emitter = Emitter::new(source);
    emitter.browser_file(class_name, namespace, &nodes, &parser.problems);

    Lowered { text: emitter.text, segments: emitter.segments, errors: emitter.errors }
}

/// Whether the view says that it runs in the browser, which its first line does.
#[must_use]
pub fn runs_in_browser(source: &[u8]) -> bool {
    source.trim_ascii_start().starts_with(b"@rendermode")
}

impl Emitter<'_> {
    fn browser_file(
        &mut self,
        class_name: &str,
        namespace: Option<&str>,
        nodes: &[Node],
        problems: &[(usize, String)],
    ) {
        if let Some(namespace) = namespace.filter(|namespace| !namespace.is_empty()) {
            self.scaffold(0, &format!("namespace {namespace};\n\n"));
        }
        self.scaffold(0, IMPORTS);
        self.imports(nodes);
        self.scaffold(0, &format!("\n[View]\npublic final class {class_name}\n{{\n"));
        for (at, message) in problems {
            self.error(*at, message.clone());
        }
        let mut parameters = Vec::new();
        let code = nodes.iter().find_map(|node| match node {
            Node::Code(range) => Some(*range),
            _ => None,
        });
        if let Some((start, end)) = code {
            self.members(start, end, &mut parameters);
        }
        self.taken(&parameters);
        self.scaffold(0, "\n    public void sharpDraw(int b0)\n    {\n");
        self.block(nodes, b"", 0);
        self.scaffold(0, "    }\n}\n");
    }

    /// The properties of the view's parameters, and the method that gives them their values, which a view that holds
    /// this one runs each time it draws it.
    fn taken(&mut self, parameters: &[Parameter]) {
        for parameter in parameters {
            let (start, end) = parameter.declaration;
            let (name, _) = named(self.source, start, end);
            self.scaffold(start, "    ");
            // `late` goes before the type, after the modifiers.
            let place = type_start(self.source, start, end);
            self.copy(start, place);
            self.scaffold(place, "late ");
            self.copy(place, name.1);
            self.scaffold(name.1, " { get; private set; }\n");
        }
        self.scaffold(0, "\n    internal void sharpTake(");
        let required = parameters.iter().filter(|parameter| parameter.default.is_none());
        let optional = parameters.iter().filter(|parameter| parameter.default.is_some());
        for (index, parameter) in required.chain(optional).enumerate() {
            let (start, end) = parameter.declaration;
            let (name, _) = named(self.source, start, end);
            if index > 0 {
                self.scaffold(start, ", ");
            }
            self.copy(type_start(self.source, start, end), name.1);
            if let Some((start, end)) = parameter.default {
                self.scaffold(start, " = ");
                self.copy(start, end);
            }
        }
        self.scaffold(0, ")\n    {\n");
        for parameter in parameters {
            let (name, _) = named(self.source, parameter.declaration.0, parameter.declaration.1);
            self.scaffold(name.0, "        this.");
            self.copy(name.0, name.1);
            self.scaffold(name.0, " = ");
            self.copy(name.0, name.1);
            self.scaffold(name.0, ";\n");
        }
        self.scaffold(0, "    }\n");
        for parameter in parameters {
            let (start, end) = parameter.declaration;
            let (name, _) = named(self.source, start, end);
            let kind = &self.source[type_start(self.source, start, end)..name.0];
            if kind.trim_ascii() == b"Html" {
                self.html_members.push(self.source[name.0..name.1].to_vec());
            }
            self.members.push(self.source[name.0..name.1].to_vec());
        }
    }

    /// Draws `nodes`, the children of an element named `parent`, as the block the local `b<number>` holds.
    fn block(&mut self, nodes: &[Node], parent: &[u8], number: usize) {
        let mut block = Block::default();
        self.collect(&spaced(self.source, nodes, parent), &mut block, false);
        let html = escape(&block.html);
        let (nodes, cells) = (block.nodes, block.cells);
        self.scaffold(0, &format!("        Drawing.open(b{number}, \"{html}\", {nodes}, {cells});\n"));
        for step in block.steps {
            self.step(step, number);
        }
    }

    fn collect<'nodes>(&self, children: &[Child<'nodes>], block: &mut Block<'nodes>, inside: bool) {
        for child in children {
            let node = match child {
                Child::Text(text) => {
                    block.html.extend_from_slice(text);
                    continue;
                }
                Child::Node(node) => node,
            };
            match node {
                Node::Text((start, end)) => block.html.extend_from_slice(&self.source[*start..*end]),
                Node::Expression(value) if self.is_html(*value) => {
                    let (cell, node) = block.place();
                    block.steps.push(Step::Html { value: *value, cell, node });
                }
                Node::Expression(value) => {
                    block.html.extend_from_slice(if inside && children.len() == 1 { ALONE } else { BESIDE });
                    let (cell, node) = (block.cell(), block.node());
                    block.steps.push(Step::Text { value: *value, cell, node });
                }
                Node::If { at, branches, otherwise } => {
                    let (cell, node) = block.place();
                    let otherwise = otherwise.as_deref();
                    block.steps.push(Step::If { branches, otherwise, at: *at, cell, node });
                }
                Node::For { at, header, body } => {
                    let (cell, node) = block.place();
                    block.steps.push(Step::For { at: *at, header: *header, body, cell, node });
                }
                Node::Match { at, subject, arms } => {
                    let (cell, node) = block.place();
                    block.steps.push(Step::Match { at: *at, subject: *subject, arms, cell, node });
                }
                Node::Element(element) => self.collect_element(element, block),
                Node::Code(_) | Node::Import(_) | Node::RenderMode => {}
                Node::Problem { at, message } => {
                    block.steps.push(Step::Problem { at: *at, message: message.clone() });
                }
            }
        }
    }

    fn collect_element<'nodes>(&self, element: &'nodes Element, block: &mut Block<'nodes>) {
        let name = String::from_utf8_lossy(&self.source[element.name.0..element.name.1]).into_owned();
        if name.starts_with(|first: char| first.is_ascii_uppercase()) {
            let (cell, node) = block.place();
            // The cell before the place's own holds the component itself.
            block.cells += 1;
            block.steps.push(Step::Component { element, name, cell, node });
            return;
        }
        let changes = element.attributes.iter().any(|attribute| self.changes(attribute));
        block.html.extend_from_slice(format!("<{name}").as_bytes());
        let node = if changes {
            block.html.extend_from_slice(b" _");
            block.node()
        } else {
            0
        };
        let checked = element.attributes.iter().any(|attribute| {
            self.source[attribute.name.0..attribute.name.1] == *b"type"
                && matches!(attribute.value, Value::Literal((start, end))
                    if matches!(&self.source[start..end], b"checkbox" | b"radio"))
        });
        for attribute in &element.attributes {
            self.collect_attribute(&name, attribute, checked, node, block);
        }
        block.html.push(b'>');
        if !element_is_void(&name) {
            self.collect(&spaced(self.source, &element.children, name.as_bytes()), block, true);
            block.html.extend_from_slice(format!("</{name}>").as_bytes());
        }
    }

    /// Whether code changes the attribute, or hears through it.
    fn changes(&self, attribute: &Attr) -> bool {
        matches!(attribute.value, Value::Expression(_)) && self.source[attribute.name.0..attribute.name.1] != *b"@key"
    }

    fn collect_attribute<'nodes>(
        &self,
        element: &str,
        attribute: &Attr,
        checked: bool,
        node: usize,
        block: &mut Block<'nodes>,
    ) {
        let name = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
        let at = attribute.name.0;
        let mut problem = |message: String| block.steps.push(Step::Problem { at, message });
        if let Some(event) = name.strip_prefix("@on") {
            let Value::Expression(value) = attribute.value else {
                return problem(format!("`{name}` takes the function the event runs, as `{name}=@this.save`."));
            };
            let cell = block.cell();
            block.steps.push(Step::Listen { event: event.to_owned(), value, cell, node });
            return;
        }
        if name == "@bind" {
            let Value::Expression(value) = attribute.value else {
                return problem("`@bind` takes the member the input shows and writes, as `@bind=@this.name`.".into());
            };
            let cell = block.cell();
            block.cells += 1;
            block.steps.push(Step::Bind { value, checked, cell, node });
            return;
        }
        if name == "@key" {
            return;
        }
        // The server's class of the view says what is wrong with an attribute, so this one only leaves it out.
        let Some(kind) = attribute_kind(element, &name) else {
            return;
        };
        match attribute.value {
            Value::None if kind == Attribute::Flag => block.html.extend_from_slice(format!(" {name}").as_bytes()),
            Value::None => block.html.extend_from_slice(format!(" {name}=\"\"").as_bytes()),
            Value::Literal((start, end)) => {
                block.html.extend_from_slice(format!(" {name}=\"").as_bytes());
                block.html.extend_from_slice(&self.source[start..end]);
                block.html.push(b'"');
            }
            Value::Expression(value) => {
                let cell = block.cell();
                block.steps.push(Step::Attribute { kind, name, value, cell, node });
            }
        }
    }

    fn step(&mut self, step: Step<'_>, number: usize) {
        match step {
            Step::Text { value: (start, end), cell, node } => {
                self.scaffold(start, &format!("        Drawing.text(b{number}, {cell}, {node}, "));
                self.copy(start, end);
                self.scaffold(end, ");\n");
            }
            Step::Html { value: (start, end), cell, node } => {
                let inner = self.branch(start, number, cell, node, 0);
                self.scaffold(start, "        ");
                self.copy(start, end);
                self.scaffold(end, &format!(".sharpDraw(b{inner});\n        Drawing.place(b{inner});\n"));
            }
            Step::Attribute { kind, name, value: (start, end), cell, node } => {
                let call = if kind == Attribute::Flag { "flag" } else { "attribute" };
                let text = match kind {
                    Attribute::Url => (".value", ""),
                    Attribute::Text => ("}", "`${"),
                    Attribute::Flag => ("", ""),
                };
                let text =
                    if kind == Attribute::Text && is_plain_text(&self.source[start..end]) { ("", "") } else { text };
                let after = if text.1.is_empty() { text.0.to_owned() } else { format!("{}`", text.0) };
                self.scaffold(
                    start,
                    &format!("        Drawing.{call}(b{number}, {cell}, {node}, \"{name}\", {}", text.1),
                );
                self.copy(start, end);
                self.scaffold(end, &format!("{after});\n"));
            }
            Step::Listen { event, value: (start, end), cell, node } => {
                // A method of the view's own runs on the view, and a parameter is the function itself.
                let method = self.source[start..end].strip_prefix(b"this.").is_some_and(|name| {
                    name.iter().all(|&byte| super::is_name_part(byte)) && !self.members.iter().any(|held| held == name)
                });
                let (before, after) = if method { ("() => ", "()") } else { ("", "") };
                self.scaffold(
                    start,
                    &format!("        Drawing.listen(b{number}, {cell}, {node}, \"{event}\", {before}"),
                );
                self.copy(start, end);
                self.scaffold(end, &format!("{after});\n"));
            }
            Step::Bind { value: (start, end), checked, cell, node } => {
                let (call, name, event) =
                    if checked { ("flag", "checked", "change") } else { ("attribute", "value", "input") };
                self.scaffold(start, &format!("        Drawing.{call}(b{number}, {cell}, {node}, \"{name}\", "));
                self.copy(start, end);
                self.scaffold(
                    end,
                    &format!(");\n        Drawing.listen(b{number}, {}, {node}, \"{event}\", () => {{ ", cell + 1),
                );
                self.copy(start, end);
                let read = if checked { "Drawing.event(\"checked\") == \"true\"" } else { "Drawing.event(\"value\")" };
                self.scaffold(end, &format!(" = {read}; }});\n"));
            }
            Step::If { branches, otherwise, at, cell, node } => {
                for (index, ((start, end), body)) in branches.iter().enumerate() {
                    self.scaffold(at, if index == 0 { "        if (" } else { " else if (" });
                    self.copy(*start, *end);
                    self.scaffold(*end, ") {\n");
                    self.inner(at, body, (number, cell, node), index);
                    self.scaffold(at, "        }");
                }
                self.scaffold(at, " else {\n");
                match otherwise {
                    Some(body) => self.inner(at, body, (number, cell, node), branches.len()),
                    None => {
                        self.scaffold(at, &format!("        Drawing.branch(b{number}, {cell}, {node}, -1);\n"));
                    }
                }
                self.scaffold(at, "        }\n");
            }
            Step::For { at, header, body, cell, node } => self.rows(at, header, body, (number, cell, node)),
            Step::Match { at, subject, arms, cell, node } => {
                self.scaffold(at, "        match (");
                self.copy(subject.0, subject.1);
                self.scaffold(subject.1, ") {\n");
                for (index, ((start, end), body)) in arms.iter().enumerate() {
                    self.scaffold(*start, "            ");
                    self.copy(*start, *end);
                    self.scaffold(*end, " => {\n");
                    self.inner(at, body, (number, cell, node), index);
                    self.scaffold(*end, "            },\n");
                }
                self.scaffold(at, "        }\n");
            }
            Step::Component { element, name, cell, node } => self.held(element, &name, (number, cell, node)),
            Step::Problem { at, message } => self.error(at, message),
        }
    }

    /// Opens the block of a place, and gives the number of the local that holds it.
    fn branch(&mut self, at: usize, outer: usize, cell: usize, node: usize, branch: usize) -> usize {
        self.builders += 1;
        let inner = self.builders;
        self.scaffold(at, &format!("        const b{inner} = Drawing.branch(b{outer}, {cell}, {node}, {branch});\n"));

        inner
    }

    fn inner(&mut self, at: usize, body: &[Node], (outer, cell, node): (usize, usize, usize), branch: usize) {
        let inner = self.branch(at, outer, cell, node, branch);
        self.block(body, b"div", inner);
        self.scaffold(at, &format!("        Drawing.place(b{inner});\n"));
    }

    fn rows(&mut self, at: usize, header: Range, body: &[Node], (outer, cell, node): (usize, usize, usize)) {
        self.builders += 1;
        let inner = self.builders;
        let key = body.iter().find_map(|node| match node {
            Node::Element(element) => element.attributes.iter().find_map(|attribute| match attribute.value {
                Value::Expression(value) if self.source[attribute.name.0..attribute.name.1] == *b"@key" => Some(value),
                _ => None,
            }),
            _ => None,
        });
        let Some((start, end)) = key else {
            self.error(
                at,
                "A row of an `@for` in the browser says which item it is, so it stays with it: write `@key=@item.id` on its element."
                    .into(),
            );
            return;
        };
        self.scaffold(at, &format!("        const r{inner} = Drawing.rows(b{outer}, {cell}, {node});\n        for ("));
        self.copy(header.0, header.1);
        self.scaffold(header.1, &format!(") {{\n        const b{inner} = Drawing.row(r{inner}, "));
        self.copy(start, end);
        self.scaffold(end, ");\n");
        self.block(body, b"tbody", inner);
        self.scaffold(at, &format!("        }}\n        Drawing.endRows(r{inner});\n"));
    }

    /// Draws the component of a tag, which is one object for as long as its place is there.
    fn held(&mut self, element: &Element, name: &str, (outer, cell, node): (usize, usize, usize)) {
        let at = element.at;
        let children = spaced(self.source, &element.children, b"div");
        self.builders += 1;
        let inner = self.builders;
        let held = cell + 1;
        self.scaffold(at, &format!("        const c{inner} = Drawing.view(b{outer}, {held}, () => new {name}());\n"));
        let content = !children.is_empty();
        if content {
            self.builders += 1;
            let child = self.builders;
            self.scaffold(at, &format!("        const h{inner} = new Html((int b{child}) => {{\n"));
            self.block(&element.children, b"div", child);
            self.scaffold(at, "        });\n");
        }
        self.scaffold(at, &format!("        c{inner}.sharpTake("));
        let mut first = true;
        for attribute in &element.attributes {
            let written = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
            if written == "@key" {
                continue;
            }
            if !first {
                self.scaffold(attribute.name.0, ", ");
            }
            first = false;
            self.scaffold(attribute.name.0, &format!("{}: ", written.trim_start_matches('@')));
            match attribute.value {
                Value::None => self.scaffold(attribute.name.1, "true"),
                Value::Literal((start, end)) => {
                    let text = escape(&self.source[start..end]);
                    self.scaffold(start, &format!("\"{text}\""));
                }
                Value::Expression((start, end)) => self.copy(start, end),
            }
        }
        if content {
            self.scaffold(at, &format!("{}content: h{inner}", if first { "" } else { ", " }));
        }
        self.scaffold(
            at,
            &format!(
                ");\n        const b{inner} = Drawing.branch(b{outer}, {cell}, {node}, 0);\n        c{inner}.sharpDraw(b{inner});\n        Drawing.place(b{inner});\n"
            ),
        );
    }

    /// Whether the expression gives `Html`, which its text says: a parameter of that type, or a call of its class.
    fn is_html(&self, (start, end): Range) -> bool {
        let written = self.source[start..end].trim_ascii();

        written.starts_with(b"Html.")
            || written.strip_prefix(b"this.").is_some_and(|name| self.html_members.iter().any(|member| member == name))
    }
}

fn element_is_void(name: &str) -> bool {
    element(name.as_bytes()).is_some_and(|element| element.void)
}

/// Whether the expression is a `string` by what it says: a text, or a choice between texts.
fn is_plain_text(written: &[u8]) -> bool {
    matches!(written.trim_ascii().last(), Some(b'"' | b'`'))
}

/// The children of an element named `parent`, with each run of white space as one space, and none where the element
/// starts or ends or keeps none.
fn spaced<'nodes>(source: &[u8], nodes: &'nodes [Node], parent: &[u8]) -> Vec<Child<'nodes>> {
    if LOOSE.contains(&parent) {
        return nodes.iter().map(Child::Node).collect();
    }
    let shown: Vec<&Node> =
        nodes.iter().filter(|node| !matches!(node, Node::Code(_) | Node::Import(_) | Node::RenderMode)).collect();
    let mut children: Vec<Child<'nodes>> = Vec::with_capacity(shown.len());
    for node in shown {
        let Node::Text((start, end)) = node else {
            children.push(Child::Node(node));
            continue;
        };
        // Texts a comment stood between are one.
        let mut text = match children.pop() {
            Some(Child::Text(text)) => text,
            Some(other) => {
                children.push(other);
                Vec::new()
            }
            None => Vec::new(),
        };
        for &byte in &source[*start..*end] {
            if !byte.is_ascii_whitespace() {
                text.push(byte);
            } else if text.last() != Some(&b' ') {
                text.push(b' ');
            }
        }
        children.push(Child::Text(text));
    }
    let last = children.len().saturating_sub(1);
    for (index, child) in children.iter_mut().enumerate() {
        if let Child::Text(text) = child {
            if index == 0 && text.first() == Some(&b' ') {
                text.remove(0);
            }
            if index == last && text.last() == Some(&b' ') {
                text.pop();
            }
        }
    }
    let tight = TIGHT.contains(&parent);
    children.retain(|child| !matches!(child, Child::Text(text) if text.is_empty() || tight && text == b" "));

    children
}

/// The name a property's declaration gives, and where its accessors start.
fn named(source: &[u8], start: usize, end: usize) -> (Range, usize) {
    let accessors = source[start..end].iter().rposition(|byte| *byte == b'{').map_or(end, |at| start + at);
    let mut last = accessors;
    while last > start && source[last - 1].is_ascii_whitespace() {
        last -= 1;
    }
    let mut first = last;
    while first > start && super::is_name_part(source[first - 1]) {
        first -= 1;
    }

    ((first, last), accessors)
}

/// Where a property's type starts, after its modifiers.
fn type_start(source: &[u8], start: usize, end: usize) -> usize {
    const MODIFIERS: [&[u8]; 6] = [b"public", b"internal", b"protected", b"private", b"required", b"override"];
    let mut at = start;
    loop {
        while at < end && source[at].is_ascii_whitespace() {
            at += 1;
        }
        let word = source[at..end].iter().position(|byte| !super::is_name_part(*byte)).map_or(end, |found| at + found);
        if !MODIFIERS.contains(&&source[at..word]) {
            return at;
        }
        at = word;
    }
}
