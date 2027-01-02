//! What a view's class does in the browser: [`Emitter::draw`] writes its `draw`, which makes the page, or takes the one
//! the server sent, and gives each part that can change a function of its own.
//!
//! A part that can't change is one text of HTML. Any other part reads what it shows each time it runs, a loop's value
//! out of the `State` the loop keeps it in, and a parameter after it said that it reads the parameters.

use std::fmt::Write;

use super::Attr;
use super::Element;
use super::Emitter;
use super::Node;
use super::Parameter;
use super::Range;
use super::Value;
use super::escape;
use super::is_destructured;
use super::is_name_start;
use super::named_loop;
use super::parameter_name;
use super::row_element;
use super::writes_name;

/// A loop a part of the page is in: how the loop names its value, the names it gives, and the `State` that holds it.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pattern: String,
    names: Vec<String>,
    held: String,
}

/// What a part of the page that can change is, as the methods of `Sharp.Web.PagePart` are.
const SCOPE: &str = "scope";

/// The elements that hold text alone, where a browser reads no comment.
const TEXT_ELEMENTS: &[&str] = &["script", "style", "textarea", "title"];

/// What stands inside an element: what no value takes away, one text, or parts of their own.
enum Holds {
    Still,
    Text,
    Parts,
}

/// The HTML of an element with all within it that no value takes away, and the elements of it that something changes, in
/// the order of the file.
#[derive(Default)]
struct Stamp<'element> {
    html: Vec<u8>,
    changing: Vec<&'element Element>,
}

/// Whether the element is one each page has, which the page takes as it is.
fn is_frame(name: &[u8]) -> bool {
    matches!(name, b"html" | b"head" | b"body")
}

impl Emitter<'_> {
    /// The methods that draw the view and that take what it is given anew.
    pub(super) fn draw(
        &mut self,
        class_name: &str,
        nodes: &[Node],
        parameters: &[Parameter],
        mounts: bool,
        passes: bool,
    ) {
        if !parameters.is_empty() || passes {
            self.scaffold(0, "\n    private ViewSignal parameters = new ViewSignal();\n");
        }
        self.scaffold(0, "\n    public ViewNode render() => new ViewEmpty();\n");
        self.scaffold(0, &format!("\n    public void take({class_name} next)\n    {{\n"));
        for parameter in parameters {
            let (start, end) = parameter_name(self.source, parameter);
            let name = String::from_utf8_lossy(&self.source[start..end]).into_owned();
            self.scaffold(start, &format!("        this.{name} = next.{name};\n"));
        }
        if passes {
            self.scaffold(0, "        this.attributes = next.attributes;\n");
        }
        if !parameters.is_empty() || passes {
            self.scaffold(0, "        this.parameters.changed();\n");
        }
        self.scaffold(0, &format!("    }}\n\n    public void draw(ViewPart {SCOPE})\n    {{\n"));
        if self.names_page {
            self.scaffold(0, &format!("const dom = {SCOPE}.dom;\n"));
        }
        self.reads_parameters = !parameters.is_empty() || passes;
        self.drawn(nodes, SCOPE);
        if mounts {
            let mount = self.mount();
            self.scaffold(0, &format!("{SCOPE}.mounted({mount});\n"));
        }
        self.scaffold(0, "    }\n");
    }

    /// Writes the statements that draw `nodes` into `scope`.
    fn drawn(&mut self, nodes: &[Node], scope: &str) {
        let nodes: Vec<&Node> = self.printed(nodes);
        let mut still: Option<(usize, Vec<u8>)> = None;

        for node in nodes {
            if let Some(html) = self.unchanging(node) {
                still.get_or_insert_with(|| (node.at().unwrap_or(0), Vec::new())).1.extend_from_slice(&html);
                continue;
            }
            self.still(still.take(), scope);
            self.part(node, scope);
        }
        self.still(still.take(), scope);
    }

    /// Writes the HTML that can't change, with the number of nodes it is in the page.
    fn still(&mut self, html: Option<(usize, Vec<u8>)>, scope: &str) {
        if let Some((at, html)) = html {
            self.scaffold(at, &format!("{scope}.html(\"{}\", {});\n", escape(&html), count(&html)));
        }
    }

    /// The HTML of a node no value changes, or `None`.
    fn unchanging(&self, node: &Node) -> Option<Vec<u8>> {
        let element = match node {
            Node::Text((start, end)) => return Some(self.source[*start..*end].to_vec()),
            Node::Element(element) => element,
            _ => return None,
        };
        let name = &self.source[element.name.0..element.name.1];
        if name[0].is_ascii_uppercase() || is_frame(name) {
            return None;
        }

        let mut html = [b"<", name].concat();
        for attribute in &element.attributes {
            html.extend_from_slice(&self.written(attribute)?);
        }
        html.push(b'>');
        if !super::element_is_void(name) {
            for child in self.printed(&element.children) {
                html.extend_from_slice(&self.unchanging(child)?);
            }
            html.extend_from_slice(&[b"</", name, b">"].concat());
        }

        Some(html)
    }

    /// An attribute the file writes as a literal, as HTML, or `None`.
    fn written(&self, attribute: &Attr) -> Option<Vec<u8>> {
        let name = &self.source[attribute.name.0..attribute.name.1];
        let value = match attribute.value {
            _ if name.starts_with(b"@") => return None,
            Value::None => &[][..],
            Value::Literal((start, end)) => &self.source[start..end],
            Value::Expression(_) => return None,
        };

        Some([b" ", name, b"=\"", value, b"\""].concat())
    }

    /// Writes `() => value;`, with what the value reads named first. `value` writes the value, and `reads` are the parts
    /// of the file it is made of.
    fn function(&mut self, at: usize, reads: &[Range], value: impl FnOnce(&mut Self)) {
        self.function_of(at, "()", reads, value);
    }

    /// [`Self::function`] with the parameters the function takes.
    fn function_of(&mut self, at: usize, takes: &str, reads: &[Range], value: impl FnOnce(&mut Self)) {
        let names = self.named(reads);
        if names.is_empty() {
            self.scaffold(at, &format!("{takes} => "));
            value(self);
            return;
        }
        self.scaffold(at, &format!("{takes} => {{\n{names}return "));
        value(self);
        self.scaffold(at, ";\n}");
    }

    /// The statements that name what `reads` read of the loops around them, and say that they read the parameters.
    fn named(&self, reads: &[Range]) -> String {
        let writes =
            |name: &str| reads.iter().any(|(start, end)| writes_name(&self.source[*start..*end], name.as_bytes()));
        let mut names = String::new();
        if self.reads_parameters && writes("this") {
            names.push_str("this.parameters.read();\n");
        }
        for row in self.rows.iter().filter(|row| row.names.iter().any(|name| writes(name))) {
            let _ = writeln!(names, "const {} = {}.value;", row.pattern, row.held);
        }

        names
    }

    /// Runs `body` with each loop whose value one of `reads` names left out, since the function around `body` names it.
    fn with_named(&mut self, reads: &[Range], body: impl FnOnce(&mut Self)) -> bool {
        let source = self.source;
        let (named, kept): (Vec<Row>, Vec<Row>) = self.rows.iter().cloned().partition(|row| {
            row.names
                .iter()
                .any(|name| reads.iter().any(|(start, end)| writes_name(&source[*start..*end], name.as_bytes())))
        });
        let rows = std::mem::replace(&mut self.rows, kept);
        body(self);
        self.rows = rows;

        !named.is_empty()
    }

    fn block_name(&mut self) -> String {
        self.lists += 1;

        format!("{SCOPE}{}", self.lists)
    }

    /// Writes a function that draws `nodes` into the scope it is given.
    fn drawing(&mut self, at: usize, nodes: &[Node]) {
        let scope = self.block_name();
        self.scaffold(at, &format!("(ViewPart {scope}) => {{\n"));
        self.drawn(nodes, &scope);
        self.scaffold(at, "}");
    }

    fn part(&mut self, node: &Node, scope: &str) {
        match node {
            Node::Text(_) | Node::Code(_) | Node::Import(_) | Node::Problem { .. } => {}
            Node::Expression((start, end)) => {
                self.scaffold(*start, &format!("{scope}.print("));
                self.function(*start, &[(*start, *end)], |this| this.copy(*start, *end));
                self.scaffold(*end, ");\n");
            }
            Node::If { at, branches, otherwise } => {
                let reads: Vec<Range> = branches.iter().map(|(condition, _)| *condition).collect();
                let binds = reads.iter().any(|(start, end)| writes_name(&self.source[*start..*end], b"is"));
                self.scaffold(*at, &format!("{scope}.branch("));
                self.function(*at, &reads, |this| {
                    let names = binds || !this.rows_in(&reads).is_empty();
                    this.with_named(&reads, |this| {
                        for (place, ((start, end), body)) in branches.iter().enumerate() {
                            this.scaffold(*at, "(");
                            this.copy(*start, *end);
                            this.scaffold(*end, &format!(" ? new ViewBranch({place}, {names}, "));
                            this.drawing(*at, body);
                            this.scaffold(*at, ") : ");
                        }
                        this.scaffold(*at, &format!("new ViewBranch({}, false, ", branches.len()));
                        this.drawing(*at, otherwise.as_deref().unwrap_or_default());
                        this.scaffold(*at, &")".repeat(branches.len() + 1));
                    });
                });
                self.scaffold(*at, ");\n");
            }
            Node::Match { at, subject, arms } => {
                let reads: Vec<Range> = arms.iter().map(|(pattern, _)| *pattern).chain([*subject]).collect();
                self.scaffold(*at, &format!("{scope}.branch("));
                self.function(*at, &reads, |this| {
                    let rows = !this.rows_in(&reads).is_empty();
                    this.scaffold(*at, "match (");
                    this.copy(subject.0, subject.1);
                    this.scaffold(subject.1, ") {\n");
                    this.with_named(&reads, |this| {
                        for (place, ((start, end), body)) in arms.iter().enumerate() {
                            let pattern = &this.source[*start..*end];
                            let binds = pattern.iter().any(|byte| byte.is_ascii_whitespace() || *byte == b'(');
                            this.copy(*start, *end);
                            this.scaffold(*end, &format!(" => new ViewBranch({place}, {}, ", rows || binds));
                            this.drawing(*end, body);
                            this.scaffold(*end, "),\n");
                        }
                    });
                    this.scaffold(*at, "}");
                });
                self.scaffold(*at, ");\n");
            }
            Node::For { at, header, body } => self.loop_part(*at, *header, body, scope),
            Node::Await { at, name, state, call, loaded, loading, failed: (exception, failed) } => {
                self.scaffold(*at, &format!("{scope}.{}(", if *state { "awaitState" } else { "awaitValue" }));
                self.function_of(*at, self.page(), &[*call], |this| this.copy(call.0, call.1));
                self.scaffold(*at, ", ");
                self.drawing(*at, loading);
                for (named, body) in [(Some(*name), loaded), (*exception, failed)] {
                    let inner = self.block_name();
                    self.scaffold(*at, &format!(", (ViewPart {inner}, "));
                    match named {
                        Some((start, end)) => self.copy(start, end),
                        None => self.scaffold(*at, "Throwable thrown"),
                    }
                    self.scaffold(*at, ") => {\n");
                    self.drawn(body, &inner);
                    self.scaffold(*at, "}");
                }
                self.scaffold(*at, ");\n");
            }
            Node::Element(element) if self.source[element.name.0].is_ascii_uppercase() => {
                self.component_part(element, scope)
            }
            Node::Element(element) => self.element_part(element, scope),
        }
    }

    /// The loops whose values `reads` name.
    fn rows_in(&self, reads: &[Range]) -> Vec<&Row> {
        self.rows
            .iter()
            .filter(|row| {
                row.names.iter().any(|name| {
                    reads.iter().any(|(start, end)| writes_name(&self.source[*start..*end], name.as_bytes()))
                })
            })
            .collect()
    }

    /// Draws an element: its tag and all within it that stands there whatever a value is, as one stamp of HTML, and then
    /// what changes each of its elements.
    fn element_part(&mut self, element: &Element, scope: &str) {
        let at = element.at;
        let name = &self.source[element.name.0..element.name.1];
        self.lists += 1;
        let part = format!("part{}", self.lists);
        if is_frame(name) {
            let name = String::from_utf8_lossy(name).into_owned();
            let still: Vec<u8> =
                element.attributes.iter().filter_map(|attribute| self.written(attribute)).flatten().collect();
            self.scaffold(at, &format!("const {part} = {scope}.open(\"{name}\", \"{}\");\n", escape(&still)));
            self.changes(element, scope, &part);
            match self.holds(element) {
                Holds::Text => self.text_part(element, scope, &part),
                _ => self.drawn(&element.children, scope),
            }
            self.scaffold(at, &format!("{scope}.close();\n"));
            return;
        }

        let mut stamp = Stamp::default();
        self.stamped(element, &mut stamp, true);
        let (html, count) = (escape(&stamp.html), stamp.changing.len());
        self.scaffold(at, &format!("const {part} = {scope}.stamp(\"{html}\", {count});\n"));
        for (place, element) in stamp.changing.into_iter().enumerate() {
            let number = if place == 0 { part.clone() } else { format!("{part} + {place}") };
            self.changes(element, scope, &number);
            match self.holds(element) {
                Holds::Still => {}
                Holds::Text => self.text_part(element, scope, &number),
                Holds::Parts => {
                    self.scaffold(element.at, &format!("{scope}.into({number});\n"));
                    self.drawn(&element.children, scope);
                    self.scaffold(element.at, &format!("{scope}.close();\n"));
                }
            }
        }
    }

    /// Adds the element to the stamp, and each within it. A `#` marks one that something changes, and names its events.
    fn stamped<'element>(&self, element: &'element Element, stamp: &mut Stamp<'element>, root: bool) {
        let name = &self.source[element.name.0..element.name.1];
        let holds = self.holds(element);
        let changing = element.attributes.iter().filter(|attribute| self.written(attribute).is_none());
        let changing: Vec<&[u8]> = changing
            .map(|attribute| &self.source[attribute.name.0..attribute.name.1])
            .filter(|name| *name != b"@key")
            .collect();

        stamp.html.extend_from_slice(&[b"<", name].concat());
        if root || !changing.is_empty() || !matches!(holds, Holds::Still) {
            let events: Vec<&[u8]> = changing.iter().filter_map(|name| name.strip_prefix(b"@on")).collect();
            stamp.html.extend_from_slice(&[b" #=\"", events.join(&b' ').as_slice(), b"\""].concat());
            stamp.changing.push(element);
        }
        for html in element.attributes.iter().filter_map(|attribute| self.written(attribute)) {
            stamp.html.extend_from_slice(&html);
        }
        stamp.html.push(b'>');
        if super::element_is_void(name) {
            return;
        }
        match holds {
            Holds::Parts => {}
            // The text it shows takes the place of this one.
            Holds::Text => stamp.html.push(b' '),
            Holds::Still => {
                for child in self.printed(&element.children) {
                    match child {
                        Node::Element(element) => self.stamped(element, stamp, false),
                        Node::Text((start, end)) => stamp.html.extend_from_slice(&self.source[*start..*end]),
                        _ => {}
                    }
                }
            }
        }
        stamp.html.extend_from_slice(&[b"</", name, b">"].concat());
    }

    /// What stands inside the element.
    fn holds(&self, element: &Element) -> Holds {
        let name = &self.source[element.name.0..element.name.1];
        let children = self.printed(&element.children);
        let prints = children.iter().any(|child| matches!(child, Node::Expression(_)));
        if prints && (children.len() == 1 || TEXT_ELEMENTS.iter().any(|known| known.as_bytes() == name)) {
            return Holds::Text;
        }
        let still = children.iter().all(|child| match child {
            Node::Text(_) => true,
            Node::Element(element) => {
                let name = &self.source[element.name.0..element.name.1];

                !name[0].is_ascii_uppercase() && !is_frame(name)
            }
            _ => false,
        });
        // A choice stands only once its options do, so it is drawn around them.
        let chooses = name == b"select" && element.attributes.iter().any(|attribute| self.written(attribute).is_none());

        if still && !chooses { Holds::Still } else { Holds::Parts }
    }

    /// Writes what each attribute of the element that is no literal does to the element of the number `part`.
    fn changes(&mut self, element: &Element, scope: &str, part: &str) {
        let at = element.at;
        let source = self.source;
        let name = String::from_utf8_lossy(&source[element.name.0..element.name.1]).into_owned();
        for attribute in &element.attributes {
            let directive = &source[attribute.name.0..attribute.name.1];
            if self.written(attribute).is_some() || directive == b"@key" {
                continue;
            }
            let reads = match attribute.value {
                Value::Expression(range) => vec![range],
                _ => vec![],
            };
            let event = directive.strip_prefix(b"@on").map(|event| String::from_utf8_lossy(event).into_owned());
            match (directive, event) {
                (b"@bind" | b"@attributes", _) => self.scaffold(at, &format!("{scope}.attributes({part}, ")),
                (b"@attach", _) => self.scaffold(at, &format!("{scope}.attach({part}, ")),
                (_, Some(event)) => self.scaffold(at, &format!("{scope}.handle({part}, \"{event}\", ")),
                _ => self.scaffold(at, &format!("{scope}.attribute({part}, ")),
            }
            if directive == b"@attributes" {
                let reads = if self.reads_parameters { "this.parameters.read();\n" } else { "" };
                self.scaffold(at, &format!("() => {{\n{reads}return this.attributes;\n}}"));
            } else {
                self.function(at, &reads, |this| {
                    this.bare = true;
                    this.html_attribute(&name, attribute);
                    this.bare = false;
                });
            }
            self.scaffold(at, ");\n");
        }
    }

    /// The one text the element shows.
    fn text_part(&mut self, element: &Element, scope: &str, part: &str) {
        if let [Node::Expression((start, end))] = self.printed(&element.children)[..] {
            let (start, end) = (*start, *end);
            self.scaffold(start, &format!("{scope}.text({part}, "));
            self.function(start, &[(start, end)], |this| this.copy(start, end));
            self.scaffold(end, ");\n");
        } else {
            self.joined(element, scope, part);
        }
    }

    /// The one text of an element that holds no markup.
    fn joined(&mut self, element: &Element, scope: &str, part: &str) {
        let at = element.at;
        let source = self.source;
        let reads: Vec<Range> = element
            .children
            .iter()
            .filter_map(|child| if let Node::Expression(range) = child { Some(*range) } else { None })
            .collect();
        self.scaffold(at, &format!("{scope}.text({part}, "));
        self.function(at, &reads, |this| {
            this.scaffold(at, "ViewText.join([");
            for child in &element.children {
                match child {
                    Node::Text((start, end)) => {
                        this.scaffold(*start, &format!("Html.decodeEntities(\"{}\"), ", escape(&source[*start..*end])));
                    }
                    Node::Expression((start, end)) => {
                        this.copy(*start, *end);
                        this.scaffold(*end, ", ");
                    }
                    _ => {}
                }
            }
            this.scaffold(at, "])");
        });
        self.scaffold(at, ");\n");
    }

    fn component_part(&mut self, element: &Element, scope: &str) {
        let at = element.at;
        let name = String::from_utf8_lossy(&self.source[element.name.0..element.name.1]).into_owned();
        let content = (!element.children.is_empty()).then(|| {
            self.lists += 1;
            let content = format!("content{}", self.lists);
            self.scaffold(at, &format!("const {content} = Html.drawn({}, ", self.lists));
            self.drawing(at, &element.children);
            self.scaffold(at, ");\n");

            content
        });
        let reads: Vec<Range> = element
            .attributes
            .iter()
            .filter_map(|attribute| match attribute.value {
                Value::Expression(range) => Some(range),
                _ => None,
            })
            .collect();

        self.scaffold(at, &format!("{scope}.component("));
        self.function(at, &reads, |this| {
            this.scaffold(at, &format!("new {name}("));
            this.arguments(element);
            if let Some(content) = content {
                this.scaffold(at, &format!("content: {content}"));
            }
            this.scaffold(at, ")");
        });
        self.scaffold(
            at,
            &format!(
                ", ({name} view, ViewPart inner) => view.draw(inner), ({name} view, {name} next) => view.take(next));\n"
            ),
        );
    }

    fn loop_part(&mut self, at: usize, header: Range, body: &[Node], scope: &str) {
        let (name, values) = match named_loop(self.source, header) {
            Some(parts) => parts,
            None => match is_destructured(self.source, header).then(|| destructured(self.source, header)).flatten() {
                Some(parts) => parts,
                None => return self.counted_part(at, header, body, scope),
            },
        };
        let pattern = String::from_utf8_lossy(self.source[name.0..name.1].trim_ascii()).into_owned();
        // A type before the name says what the value is, which the loop's values say too.
        let pattern = if pattern.starts_with('[') {
            pattern
        } else {
            pattern.rsplit(|character: char| character.is_ascii_whitespace()).next().unwrap_or(&pattern).to_owned()
        };
        let names = pattern
            .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .filter(|word| !word.is_empty() && is_name_start(word.as_bytes()[0]))
            .map(str::to_owned)
            .collect();
        let row = row_element(self.source, body);

        self.scaffold(at, &format!("{scope}.each("));
        self.function(at, &[values], |this| {
            this.scaffold(at, "ViewPart.listed(");
            this.copy(values.0, values.1);
            this.scaffold(at, ")");
        });
        self.scaffold(at, ", ");
        match keyed(self.source, row, body) {
            Some((start, end)) if pattern.starts_with('[') => {
                self.scaffold(at, &format!("(value) => {{\nconst {pattern} = value;\nreturn ViewElement.keyOf("));
                self.copy(start, end);
                self.scaffold(at, ");\n}");
            }
            Some((start, end)) => {
                self.scaffold(at, &format!("({pattern}) => ViewElement.keyOf("));
                self.copy(start, end);
                self.scaffold(at, ")");
            }
            None => self.scaffold(at, "null"),
        }

        let inner = self.block_name();
        let held = format!("row{}", self.lists);
        self.scaffold(at, &format!(", {}, ({inner}, {held}) => {{\n", row.is_some()));
        self.rows.push(Row { pattern, names, held });
        match row {
            Some(node) => self.part_or_still(node, &inner),
            None => self.drawn(body, &inner),
        }
        self.rows.pop();
        self.scaffold(at, "});\n");
    }

    /// Draws the element of a row, which the page opens as a part of its own even when nothing in it changes, since the
    /// loop moves it.
    fn part_or_still(&mut self, node: &Node, scope: &str) {
        if let Node::Element(element) = node {
            self.element_part(element, scope);
        }
    }

    /// A loop that counts, or that changes what it loops over: the page draws all of it again when what it reads changes.
    fn counted_part(&mut self, at: usize, header: Range, body: &[Node], scope: &str) {
        self.lists += 1;
        let list = format!("parts{}", self.lists);
        self.scaffold(at, &format!("{scope}.branch(() => {{\n"));
        let names = self.named(&[header]);
        self.scaffold(at, &format!("{names}List<Function<void(ViewPart) uses none>> {list} = [];\nfor ("));
        self.copy(header.0, header.1);
        self.scaffold(at, &format!(") {{\n{list}.add("));
        self.with_named(&[header], |this| this.drawing(at, body));
        self.scaffold(at, &format!(");\n}}\nreturn new ViewBranch(0, true, ViewPart.all({list}));\n}});\n"));
    }

    /// The nodes that print, without the space a browser leaves out of the page: that around `<html>`, `<head>` and
    /// `<body>`.
    fn printed<'nodes>(&self, nodes: &'nodes [Node]) -> Vec<&'nodes Node> {
        let frames = nodes.iter().any(|node| {
            matches!(node, Node::Element(element)
                if is_frame(&self.source[element.name.0..element.name.1]))
        });

        nodes
            .iter()
            .filter(|node| !matches!(node, Node::Code(_) | Node::Import(_) | Node::Problem { .. }))
            .filter(|node| !(frames && matches!(node, Node::Text(_))))
            .collect()
    }
}

/// The names and the values of `const [at, name] of names.entries()`.
fn destructured(source: &[u8], header: Range) -> Option<(Range, Range)> {
    let text = &source[header.0..header.1];
    let open = text.iter().position(|byte| *byte == b'[')?;
    let close = open + text[open..].iter().position(|byte| *byte == b']')?;
    let of = close
        + 1
        + text[close + 1..]
            .windows(3)
            .position(|window| matches!(window, [b'o', b'f', after] if after.is_ascii_whitespace()))?;

    Some(((header.0 + open, header.0 + close + 1), (header.0 + of + 2, header.1)))
}

/// The value of the `@key` of a loop's one element or component.
fn keyed(source: &[u8], row: Option<&Node>, body: &[Node]) -> Option<Range> {
    let element = match row {
        Some(Node::Element(element)) => element,
        _ => body.iter().find_map(|node| match node {
            Node::Element(element) => Some(element),
            _ => None,
        })?,
    };

    element.attributes.iter().find(|attribute| source[attribute.name.0..attribute.name.1] == *b"@key").and_then(
        |attribute| match attribute.value {
            Value::Expression(range) => Some(range),
            _ => None,
        },
    )
}

/// How many nodes of a page `html`, whose elements are whole, is at its top: each element, comment and run of text.
fn count(html: &[u8]) -> usize {
    let (mut nodes, mut depth, mut index, mut in_text) = (0usize, 0usize, 0usize, false);

    while index < html.len() {
        if html[index] != b'<' {
            if depth == 0 && !in_text {
                nodes += 1;
                in_text = true;
            }
            index += 1;
            continue;
        }
        let rest = &html[index..];
        if rest.starts_with(b"<!--") {
            nodes += usize::from(depth == 0);
            in_text = in_text && depth > 0;
            index += rest.windows(3).position(|window| window == b"-->").map_or(rest.len(), |end| end + 3);
            continue;
        }
        let end = tag_end(rest);
        if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
        } else if rest.get(1).is_some_and(u8::is_ascii_alphabetic) {
            if depth == 0 {
                nodes += 1;
                in_text = false;
            }
            let name_end = rest[1..]
                .iter()
                .position(|byte| !byte.is_ascii_alphanumeric() && *byte != b'-')
                .map_or(rest.len(), |end| end + 1);
            let name = &rest[1..name_end];
            if matches!(name, b"script" | b"style") {
                let close = [b"</", name].concat();
                let body = rest.windows(close.len()).position(|window| window == close).unwrap_or(rest.len());
                index += body + tag_end(&rest[body..]);
                continue;
            }
            depth += usize::from(!super::element_is_void(name));
        } else if !rest.starts_with(b"<!") {
            if depth == 0 && !in_text {
                nodes += 1;
                in_text = true;
            }
            index += 1;
            continue;
        }
        index += end;
    }

    nodes
}

/// The length of the tag `html` starts with, whose quoted values may hold a `>`.
fn tag_end(html: &[u8]) -> usize {
    let mut quote = None;
    for (index, byte) in html.iter().enumerate() {
        match (quote, byte) {
            (Some(open), byte) if open == *byte => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(*byte),
            (None, b'>') => return index + 1,
            _ => {}
        }
    }

    html.len()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::super::lower_for_browser;
    use super::count;

    /// The body of the `draw` of the view `source`.
    fn drawn(source: &str) -> String {
        let lowered = lower_for_browser(source.as_bytes(), "Card", Some("App"));
        assert_eq!(lowered.errors, vec![]);
        let text = String::from_utf8(lowered.text).expect("the class is text");
        let opening = "public void draw(ViewPart scope)\n    {\n";
        let start = text.find(opening).expect("the class has a `draw`") + opening.len();

        text[start..].split("\n    }\n").next().expect("its `draw` ends").to_owned()
    }

    #[test]
    fn what_no_value_changes_is_one_text_of_html() {
        assert_eq!(
            drawn("<p class=\"a\">Hi <b>you</b></p><!-- x --> there<br>"),
            "scope.html(\"<p class=\\\"a\\\">Hi <b>you</b></p><!-- x --> there<br>\", 4);"
        );
    }

    #[test]
    fn a_value_is_a_part_of_its_own() {
        assert_eq!(
            drawn(
                "<p id=\"a\" title=@this.name>@this.count.value</p>\n@code {\n    private State<int> count = State.of(0);\n}"
            ),
            "const part1 = scope.stamp(\"<p #=\\\"\\\" id=\\\"a\\\"> </p>\", 1);\n\
             scope.attribute(part1, () => ViewAttribute.of(\"title\", this.name));\n\
             scope.text(part1, () => this.count.value);\n\
             scope.html(\"\\n\", 1);"
        );
    }

    #[test]
    fn a_row_reads_its_value_from_the_state_that_holds_it() {
        assert_eq!(
            drawn(
                "<ul>@for (const order of this.orders) {\n  <li @key=@order.id @onclick=@(() => this.pick(order.id))>@order.name</li>\n}</ul>"
            ),
            "const part1 = scope.stamp(\"<ul #=\\\"\\\"></ul>\", 1);\n\
             scope.into(part1);\n\
             scope.each(() => ViewPart.listed( this.orders), (order) => ViewElement.keyOf(order.id), true, (scope2, row2) => {\n\
             const part3 = scope2.stamp(\"<li #=\\\"click\\\"> </li>\", 1);\n\
             scope2.handle(part3, \"click\", () => {\nconst order = row2.value;\nreturn ViewAttribute.on(\"click\", () => this.pick(order.id));\n});\n\
             scope2.text(part3, () => {\nconst order = row2.value;\nreturn order.name;\n});\n\
             });\n\
             scope.close();"
        );
    }

    /// An element within another is a part of its stamp, and takes the number of its place among those something changes.
    /// What an element holds beside other things is drawn into it.
    #[test]
    fn an_element_is_drawn_with_all_that_stands_in_it_whatever_a_value_is() {
        assert_eq!(
            drawn("<tr><td>@this.id</td><td><b>x</b><i title=@this.name>y</i></td><td>No. @this.id</td></tr>"),
            "const part1 = scope.stamp(\"<tr #=\\\"\\\"><td #=\\\"\\\"> </td><td><b>x</b><i #=\\\"\\\">y</i></td><td #=\\\"\\\"></td></tr>\", 4);\n\
             scope.text(part1 + 1, () => this.id);\n\
             scope.attribute(part1 + 2, () => ViewAttribute.of(\"title\", this.name));\n\
             scope.into(part1 + 3);\n\
             scope.html(\"No. \", 1);\n\
             scope.print(() => this.id);\n\
             scope.close();"
        );
    }

    /// A block whose condition names the row reads it there, so its parts read no row again.
    #[test]
    fn a_condition_that_names_the_row_draws_its_block_again_with_it() {
        let drawn = drawn("@for (const order of this.orders) { <p>@if (order.paid) { @order.name }</p> }");

        assert!(
            drawn.contains(
                "scope1.branch(() => {\nconst order = row1.value;\nreturn (order.paid ? new ViewBranch(0, true, (ViewPart scope3) => {\n"
            ),
            "{drawn}"
        );
        assert!(drawn.contains("scope3.print(() => order.name);"), "{drawn}");
    }

    #[test]
    fn a_component_takes_what_it_is_given_anew() {
        assert_eq!(
            drawn(
                "<Row order=@this.order @onclick=@this.pick>@this.name</Row>\n@code {\n    [Parameter] public Order order { get; init; }\n}"
            ),
            "const content1 = Html.drawn(1, (ViewPart scope2) => {\n\
             scope2.print(() => {\nthis.parameters.read();\nreturn this.name;\n});\n\
             });\n\
             scope.component(() => {\nthis.parameters.read();\nreturn new Row(order: this.order, attributes: [ViewAttribute.on(\"click\", this.pick), ], content: content1);\n}, \
             (Row view, ViewPart inner) => view.draw(inner), (Row view, Row next) => view.take(next));\n\
             scope.html(\"\\n\", 1);"
        );
    }

    /// The library takes each shape of a handler by a method of its own.
    #[test]
    fn a_handler_is_taken_by_what_it_takes_and_whether_it_waits() {
        let code = "\n@code {\n    [Parameter] public Function<Async<void>(DomEvent)> save { get; init; }\n    private void up() => this.count.update(n => n + 1);\n    private async void load(DomEvent event) { }\n}";
        for (handler, method) in [
            ("this.up", "on"),
            ("this.load", "onEventAsync"),
            ("this.save", "onEventAsync"),
            ("Picked.clear", "on"),
            ("(() => this.up())", "on"),
            ("((DomEvent e) => e.preventDefault())", "onEvent"),
            ("(async () => { await this.load(1); })", "onAsync"),
            ("(() => this.load(1))", "onAsync"),
        ] {
            let drawn = drawn(&format!("<b @onclick=@{handler}>x</b>{code}"));
            assert!(drawn.contains(&format!("ViewAttribute.{method}(\"click\", ")), "{handler}: {drawn}");
        }
    }

    #[test]
    fn the_nodes_of_html_are_counted_as_a_browser_makes_them() {
        for (html, nodes) in [
            ("", 0),
            ("a &amp; b", 1),
            ("<p>a</p>", 1),
            (" <p title=\"a > b\">a</p> ", 3),
            ("a<br>b", 3),
            ("a<!-- <p> -->b", 3),
            ("<script>if (a < b) { x = \"<p>\" }</script><i>y</i>", 2),
            ("1 < 2", 1),
        ] {
            assert_eq!(count(html.as_bytes()), nodes, "{html}");
        }
    }
}
