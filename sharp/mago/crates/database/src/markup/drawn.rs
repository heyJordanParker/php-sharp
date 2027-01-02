//! Lowers a view that runs in the browser, or that one of those shows, to the class both the server and the browser
//! draw it with.
//!
//! The class has one method that draws it, `sharpDraw`, which names each place of the view that can change and gives
//! its value to `Sharp.Web.Drawing`. On the server that writes the view's HTML. In the browser it makes the view of the
//! HTML the server sent, and after each event changes the places whose value is another than before. Each run of markup
//! that is there whole or not at all is a block: the view, a branch of an `@if`, a row of an `@for`. A block's HTML is
//! one literal with a mark at each place that code fills, and the nodes the code changes are numbered in its order.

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
use super::elements::kind_taking;
use super::elements::misplaced;
use super::elements::wrong_attribute;
use super::elements::wrong_element;
use super::elements::wrong_event;
use super::escape;
use crate::script;
use crate::script::Given;
use crate::script::Scripts;
use crate::script::Tag;

const IMPORTS: &str = "import Sharp.Encoding.Json;\nimport Sharp.Net.Url;\nimport Sharp.Text.Component;\nimport Sharp.Text.Html;\nimport Sharp.Text.View;\nimport Sharp.Web.Drawing;\n";

/// What a view that gives an element to JavaScript imports too.
const ATTACHES: [&str; 2] = ["Sharp.Web.JsValue", "Sharp.Web.Packages"];

/// What the children of a component of JavaScript's stand in, which white space beside a line's end is no part of.
const TAG: &[u8] = b"sharp-tag";

/// Starts every mark of a block's HTML. No view's text holds it, so one search finds the next place.
const MARK: u8 = 1;

/// The comments that stand for a text alone in its element, a text beside other nodes, and a place another block goes,
/// as sharp/runtime/src/page.rs and sharp/runtime/browser/page.js read them.
const ALONE: &[u8] = b"<!--\x010-->";
const BESIDE: &[u8] = b"<!--\x011-->";
const PLACE: &[u8] = b"<!--\x012-->";

/// The comment the server writes the tags of the page's files for, where its head ends.
const FILES: &[u8] = b"<!--\x013-->";

const BOX: &[u8] = b"<sharp-box>";
const BOX_END: &[u8] = b"</sharp-box>";

/// Where a view is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Server,
    Browser,
}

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

/// The elements in which a browser reads each `<` as text, so a mark stands for all they hold.
const PLAIN: [&str; 2] = ["title", "textarea"];

/// What one place of a block does when it is drawn.
enum Step<'nodes> {
    /// The whole text of an element that holds nothing but text.
    Joined {
        children: &'nodes [Node],
        cell: usize,
        node: usize,
    },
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
    /// `@attach`: gives the element to a function once it stands in the page.
    Attach {
        value: Range,
        cell: usize,
        node: usize,
    },
    /// `@bind`: shows the value, and writes it at each change.
    Bind {
        value: Range,
        checked: bool,
        /// Whether it is a `<select>`.
        chosen: bool,
        cell: usize,
        node: usize,
    },
    If {
        boxed: bool,
        branches: &'nodes [(Range, Vec<Node>)],
        otherwise: Option<&'nodes [Node]>,
        at: usize,
        cell: usize,
        node: usize,
    },
    For {
        boxed: bool,
        at: usize,
        header: Range,
        body: &'nodes [Node],
        cell: usize,
        node: usize,
    },
    Match {
        boxed: bool,
        at: usize,
        subject: Range,
        arms: &'nodes [(Range, Vec<Node>)],
        cell: usize,
        node: usize,
    },
    Await {
        boxed: bool,
        at: usize,
        name: Range,
        call: Range,
        /// What shows once the value came, before, and if it failed.
        bodies: [Option<&'nodes [Node]>; 3],
        cell: usize,
        node: usize,
    },
    Component {
        element: &'nodes Element,
        name: String,
        cell: usize,
        node: usize,
    },
    /// A component of JavaScript's.
    Script {
        element: &'nodes Element,
        import: String,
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

    /// As [`Self::place`], in a box of its own where `boxed` says so.
    fn boxed(&mut self, boxed: bool) -> (usize, usize) {
        if !boxed {
            return self.place();
        }
        self.html.extend_from_slice(BOX);
        let place = self.place();
        self.html.extend_from_slice(BOX_END);

        place
    }
}

/// What the function that a form runs takes.
struct Sent {
    kind: Vec<u8>,
    waits: bool,
}

/// A node with its white space as the page holds it.
enum Child<'nodes> {
    Text(Vec<u8>),
    Node(&'nodes Node),
}

/// Lowers the markup of a file named `class_name`, in `namespace`, to the class that draws it on `side`.
#[must_use]
pub fn lower_drawn(source: &[u8], class_name: &str, namespace: Option<&str>, side: Side, scripts: &Scripts) -> Lowered {
    let mut parser = Parser { source, position: 0, block_depth: 0, problems: Vec::new() };
    let nodes = parser.nodes(&mut Vec::new());
    let mut emitter = Emitter::new(source);
    emitter.side = Some(side);
    emitter.script_imports(&nodes, scripts, namespace.unwrap_or_default());
    emitter.remotes = nodes
        .iter()
        .filter_map(|node| match node {
            Node::Inject { kind, .. } => Some(&source[kind.0..kind.1]),
            _ => None,
        })
        .filter(|class| scripts.is_remote(class))
        .map(<[u8]>::to_vec)
        .collect();
    emitter.served = emitter.served(&nodes, namespace.unwrap_or_default());
    emitter.has_packages = !scripts.is_empty();
    emitter.lacks_packages = side == Side::Server && (emitter.shows_neighbor || scripts.reached(source));
    emitter.drawn_file(class_name, namespace.unwrap_or_default(), &nodes, &parser.problems, side);

    Lowered { text: emitter.text, segments: emitter.segments, errors: emitter.errors, tags: emitter.tags }
}

/// Whether the view says that it runs in the browser, which its first line after any comment does.
#[must_use]
pub fn runs_in_browser(source: &[u8]) -> bool {
    after_comments(source).starts_with(b"@rendermode")
}

/// The source after the white space and the comments it starts with.
pub(super) fn after_comments(source: &[u8]) -> &[u8] {
    let mut left = source.trim_ascii_start();
    while let Some(end) = left.strip_prefix(b"@*").and_then(|rest| rest.windows(2).position(|word| word == b"*@")) {
        left = left[end + 4..].trim_ascii_start();
    }

    left
}

/// Whether the view is drawn as a page is: it runs in the browser, or writes the head of a page, which names the files
/// each page of the app loads.
#[must_use]
pub fn is_drawn(source: &[u8]) -> bool {
    runs_in_browser(source) || source.windows(b"</head>".len()).any(|word| word == b"</head>")
}

/// The short name of each component the view shows: by a tag, or as what a function gives a component to draw.
#[must_use]
pub fn shown_components(source: &[u8]) -> Vec<Vec<u8>> {
    let named = |before: &'static [u8]| {
        let places = source
            .windows(before.len() + 1)
            .enumerate()
            .filter(move |(_, word)| word.starts_with(before) && word.last().is_some_and(u8::is_ascii_uppercase));

        places.map(move |(at, _)| {
            source[at + before.len()..].iter().copied().take_while(|&byte| super::is_name_part(byte)).collect()
        })
    };

    named(b"<").chain(named(b"new ")).collect()
}

/// The tags of components of JavaScript's in the view of the namespace, which `scripts` says the names of.
#[must_use]
pub fn script_tags(source: &[u8], namespace: Option<&str>, scripts: &Scripts) -> Vec<Tag> {
    if scripts.is_empty() { Vec::new() } else { lower_drawn(source, "View", namespace, Side::Browser, scripts).tags }
}

impl Emitter<'_> {
    /// Keeps what the view imports of JavaScript's, and what it shows of its own namespace's, which needs no import.
    fn script_imports(&mut self, nodes: &[Node], scripts: &Scripts, namespace: &str) {
        for node in nodes {
            match node {
                Node::Import((start, end)) if scripts.holds(self.source[*start..*end].trim_ascii()) => {
                    self.scripts.push(String::from_utf8_lossy(self.source[*start..*end].trim_ascii()).into_owned());
                }
                Node::Code(range) => self.code = *range,
                _ => {}
            }
        }
        for name in shown_components(self.source) {
            let name = String::from_utf8_lossy(&name).into_owned();
            let whole = format!("{namespace}.{name}");
            let imported = nodes.iter().any(|node| match node {
                Node::Import((start, end)) => {
                    script::short(&String::from_utf8_lossy(self.source[*start..*end].trim_ascii())) == name
                }
                _ => false,
            });
            if !imported && scripts.is_file(&whole) && !self.scripts.contains(&whole) {
                self.scripts.push(whole);
                self.shows_neighbor = true;
            }
        }
    }

    /// The name of each object the view calls on the server, and the whole name of its class.
    fn served(&self, nodes: &[Node], namespace: &str) -> Vec<(Vec<u8>, String)> {
        let text = |(start, end): Range| String::from_utf8_lossy(self.source[start..end].trim_ascii()).into_owned();
        let imports: Vec<String> = nodes
            .iter()
            .filter_map(|node| match node {
                Node::Import(range) => Some(text(*range)),
                _ => None,
            })
            .collect();
        let injected = nodes.iter().filter_map(|node| match node {
            Node::Inject { kind, name } if self.remotes.iter().any(|remote| *remote == self.source[kind.0..kind.1]) => {
                Some((text(*kind), self.source[name.0..name.1].to_vec()))
            }
            _ => None,
        });

        injected
            .map(|(kind, name)| {
                let imported = imports.iter().find(|import| script::short(import) == kind).cloned();
                let own = || if namespace.is_empty() { kind.clone() } else { format!("{namespace}.{kind}") };

                (name, imported.unwrap_or_else(own))
            })
            .collect()
    }

    fn drawn_file(
        &mut self,
        class_name: &str,
        namespace: &str,
        nodes: &[Node],
        problems: &[(usize, String)],
        side: Side,
    ) {
        if !namespace.is_empty() {
            self.scaffold(0, &format!("namespace {namespace};\n\n"));
        }
        self.scaffold(0, IMPORTS);
        let only_tags = self.only_tags();
        self.imports(nodes, &only_tags);
        if self.source.windows(8).any(|word| word == b"@attach=") {
            for name in ATTACHES {
                let held = nodes.iter().any(|node| {
                    matches!(node, Node::Import((start, end)) if self.source[*start..*end].trim_ascii() == name.as_bytes())
                });
                if !held {
                    self.scaffold(0, &format!("import {name};\n"));
                }
            }
        }
        if self.has_packages {
            self.scaffold(0, "import Sharp.Web.Drawn;\n");
        }
        if side == Side::Server {
            self.scaffold(0, "import Sharp.Web.RemoteCall;\nimport Sharp.Web.ServedPage;\n");
        }
        let failure = "import Sharp.Web.PackageException;";
        if self.lacks_packages && !contains(self.source, failure.as_bytes()) {
            self.scaffold(0, &format!("{failure}\n"));
        }
        let imported = self.text.len();
        let kind = if self.has_packages { "Drawn" } else { "Component" };
        self.scaffold(0, &format!("\n[View]\npublic final class {class_name} : {kind}\n{{\n"));
        let mut wrong = problems.to_vec();
        self.misuses(nodes, &mut Vec::new(), &mut wrong);
        for (at, message) in wrong {
            self.error(at, message);
        }
        let mut parameters = Vec::new();
        let code = nodes.iter().find_map(|node| match node {
            Node::Code(range) => Some(*range),
            _ => None,
        });
        if let Some((start, end)) = code {
            self.members(start, end, &mut parameters);
        }
        for node in nodes {
            if let Node::Inject { kind, name } = node {
                self.injected(*kind, *name, side);
            }
        }
        self.taken(class_name, &parameters);
        if self.has_packages {
            self.taken_from(class_name, &parameters);
        }
        let page = nodes.iter().any(|node| matches!(node, Node::RenderMode));
        let named = if namespace.is_empty() { class_name.to_owned() } else { format!("{namespace}.{class_name}") };
        self.rendered(&named, page && side == Side::Server, &parameters);
        if page && side == Side::Browser {
            self.started(class_name, &parameters);
        }
        if let Some((start, end)) = code {
            self.derived_members(start, end);
        }
        self.scaffold(0, "\n    public void sharpDraw(int sharpB0)\n    {\n");
        for name in self.derived.clone() {
            self.scaffold(0, &format!("        this.sharpKept{} = null;\n", capital(&name)));
        }
        self.block(nodes, b"", 0);
        self.scaffold(0, "    }\n}\n");
        self.import_tags(imported);
    }

    /// Writes what keeps the value of each property that works it out and that the markup reads more than once, as
    /// Svelte's `$derived` does: nothing changes while a view is drawn, so the value is the same at each place.
    fn derived_members(&mut self, start: usize, end: usize) {
        let mut at = start;
        while at < end {
            at += self.source[at..end].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
            let member = (at, super::member_end(self.source, at, end));
            at = member.1.max(at + 1);
            let Some((kind, name)) = derived(self.source, member) else { continue };
            let wanted = [b"this.", name].concat();
            let places = self.source.windows(wanted.len()).enumerate().filter(|(place, word)| {
                *word == wanted
                    && !(start..end).contains(place)
                    && !self.source.get(place + wanted.len()).is_some_and(|&byte| super::is_name_part(byte))
            });
            // What stands in the rows of a list is read for each of them.
            let times: usize =
                places.map(|(place, _)| if contains(&self.source[..place], b"@for") { 2 } else { 1 }).sum();
            if times < 2 {
                continue;
            }
            let (kind, name) = (String::from_utf8_lossy(kind).into_owned(), name.to_vec());
            let (called, own) = (String::from_utf8_lossy(&name).into_owned(), capital(&name));
            self.scaffold(
                member.0,
                &format!(
                    "    private {kind}? sharpKept{own} = null;\n    private {kind} sharpOnce{own}() => this.sharpKept{own} ??= this.{called};\n"
                ),
            );
            self.derived.push(name);
        }
    }

    /// Copies an expression the drawing reads as it goes.
    fn value(&mut self, start: usize, end: usize) {
        let mut from = start;
        // A function runs after the drawing, when what it reads may be another.
        if !self.derived.is_empty() && !contains(&self.source[start..end], b"=>") {
            for at in start..end {
                let Some(rest) = self.source[at..end].strip_prefix(b"this.") else { continue };
                let length = rest.iter().take_while(|&&byte| super::is_name_part(byte)).count();
                if at > start && super::is_name_part(self.source[at - 1])
                    || !self.derived.iter().any(|name| *name == rest[..length])
                {
                    continue;
                }
                let name = capital(&rest[..length]);
                self.copy(from, at + 5);
                from = at + 5 + length;
                self.scaffold(at + 5, &format!("sharpOnce{name}()"));
            }
        }
        self.copy(from, end);
    }

    /// Each import that only tags use, whose classes are [`Self::import_tags`]'s.
    fn only_tags(&self) -> Vec<String> {
        let imports = self.scripts.iter().filter(|import| {
            let member = [script::short(import).as_bytes(), b"."].concat();

            !self.source.windows(member.len()).enumerate().any(|(at, word)| {
                *word == *member
                    && !script::of_an_import(self.source, at)
                    && at.checked_sub(1).is_none_or(|before| {
                        let before = self.source[before];

                        !matches!(before, b'.' | b'<' | b'/') && !super::is_name_part(before)
                    })
            })
        });

        imports.cloned().collect()
    }

    /// Writes the imports of the classes that draw the view's components of JavaScript's, where the imports end.
    fn import_tags(&mut self, at: usize) {
        let mut classes: Vec<String> = self
            .tags
            .iter()
            .map(|tag| match tag.import.rsplit_once('.') {
                Some((namespace, _)) => format!("import {namespace}.{};\n", tag.class),
                None => format!("import {};\n", tag.class),
            })
            .collect();
        classes.sort_unstable();
        classes.dedup();
        let text = classes.concat();
        if text.is_empty() {
            return;
        }
        let length = text.len() as u32;
        self.text.splice(at..at, text.into_bytes());
        let place = self.segments.partition_point(|segment| (segment.generated as usize) < at);
        for segment in &mut self.segments[place..] {
            segment.generated += length;
        }
        for error in self.errors.iter_mut().filter(|error| error.start as usize >= at) {
            error.start += length;
            error.end += length;
        }
        self.segments.insert(place, super::Segment::new(at, 0, length as usize, false));
    }

    /// The object of a class whose methods stay on the server. Only an event calls one, and events are the browser's.
    fn injected(&mut self, kind: Range, name: Range, side: Side) {
        self.scaffold(kind.0, "    private ");
        self.copy(kind.0, kind.1);
        self.scaffold(name.0, " ");
        self.copy(name.0, name.1);
        // What is no class of the server's is the page's own, and one object for as long as the tab is open. The server
        // draws the page for everyone, so it makes one for each drawing.
        if !self.remotes.iter().any(|remote| *remote == self.source[kind.0..kind.1]) {
            let (before, after) = match side {
                Side::Server => ("", "()"),
                Side::Browser => ("Drawing.shared(() => ", "())"),
            };
            self.scaffold(name.1, &format!(" {{ get; }} = {before}new "));
            self.copy(kind.0, kind.1);
            self.scaffold(kind.1, &format!("{after};\n"));
            return;
        }
        match side {
            Side::Server => {
                self.scaffold(name.1, " => Drawing.injected<");
                self.copy(kind.0, kind.1);
                self.scaffold(kind.1, ">();\n");
            }
            Side::Browser => {
                self.scaffold(name.1, " { get; } = new ");
                self.copy(kind.0, kind.1);
                self.scaffold(kind.1, "();\n");
            }
        }
    }

    /// The properties of the view's parameters, the constructor, and the method that gives the parameters their values
    /// again, which a view that holds this one runs each time it draws it.
    fn taken(&mut self, class_name: &str, parameters: &[Parameter]) {
        if parameters.is_empty() {
            return;
        }
        for parameter in parameters {
            let (start, end) = parameter.declaration;
            let (name, _) = named(self.source, start, end);
            self.scaffold(start, "    ");
            self.copy(start, name.1);
            self.scaffold(name.1, " { get; private set; }\n");
        }
        for head in [format!("public {class_name}"), "public void sharpTake".to_owned()] {
            self.scaffold(0, &format!("\n    {head}("));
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
        }
        for parameter in parameters {
            let (start, end) = parameter.declaration;
            let (name, _) = named(self.source, start, end);
            if self.source[type_start(self.source, start, end)..name.0].trim_ascii() == b"Html" {
                self.html_members.push(self.source[name.0..name.1].to_vec());
            }
            self.members.push(self.source[name.0..name.1].to_vec());
        }
    }

    /// The method that gives the view's parameters the values another view of its class was made with.
    fn taken_from(&mut self, class_name: &str, parameters: &[Parameter]) {
        self.scaffold(0, "\n    public bool sharpFrom(Component other)");
        if parameters.is_empty() {
            self.scaffold(0, &format!(" => other is {class_name};\n"));
            return;
        }
        self.scaffold(0, &format!("\n    {{\n        if (other is {class_name} next) {{\n            this.sharpTake("));
        let required = parameters.iter().filter(|parameter| parameter.default.is_none());
        let optional = parameters.iter().filter(|parameter| parameter.default.is_some());
        for (index, parameter) in required.chain(optional).enumerate() {
            let (name, _) = named(self.source, parameter.declaration.0, parameter.declaration.1);
            self.scaffold(name.0, if index > 0 { ", next." } else { "next." });
            self.copy(name.0, name.1);
        }
        self.scaffold(0, ");\n\n            return true;\n        }\n\n        return false;\n    }\n");
    }

    /// The method that gives the view's HTML: a page's also holds what the browser starts it with.
    fn rendered(&mut self, named_as: &str, page: bool, parameters: &[Parameter]) {
        if !page {
            self.scaffold(0, "\n    public Html render() => Html.drawn((int block) => { this.sharpDraw(block); });\n");
            return;
        }
        self.scaffold(0, &format!("\n    public Html render() => ServedPage.html(\"{named_as}\", "));
        if parameters.is_empty() {
            self.scaffold(0, "\"[]\"");
        } else {
            self.scaffold(0, "Json.encode([");
            for parameter in parameters {
                let (name, _) = named(self.source, parameter.declaration.0, parameter.declaration.1);
                self.scaffold(name.0, "this.");
                self.copy(name.0, name.1);
                self.scaffold(name.0, ", ");
            }
            self.scaffold(0, "])");
        }
        self.scaffold(0, ", (int block) => { this.sharpDraw(block); });\n");
    }

    /// The method that starts the page in the browser, from what the server drew it with.
    fn started(&mut self, class_name: &str, parameters: &[Parameter]) {
        self.scaffold(0, "\n    public static void sharpStart()\n    {\n");
        self.scaffold(0, &format!("        const page = new {class_name}("));
        for (place, parameter) in parameters.iter().enumerate() {
            let (start, end) = parameter.declaration;
            let (name, _) = named(self.source, start, end);
            self.copy(name.0, name.1);
            self.scaffold(name.0, ": Drawing.given<");
            self.copy(type_start(self.source, start, end), trimmed_end(self.source, name.0));
            self.scaffold(name.0, &format!(">({place}), "));
        }
        self.scaffold(0, ");\n        Drawing.run(() => { page.sharpDraw(0); });\n    }\n");
    }

    /// Draws `nodes`, the children of an element named `parent`, as the block the local `b<number>` holds.
    fn block(&mut self, nodes: &[Node], parent: &[u8], number: usize) {
        self.filled(&spaced(self.source, nodes, parent), number, parent == TAG);
    }

    /// Draws the children of a component of JavaScript's as the block `number`.
    fn boxed_block(&mut self, nodes: &[&Node], number: usize) {
        self.filled(&spaced(self.source, nodes.iter().copied(), TAG), number, true);
    }

    fn filled(&mut self, children: &[Child<'_>], number: usize, boxed: bool) {
        let mut block = Block::default();
        self.collect(children, &mut block, false, boxed);
        let html = escape(&block.html);
        let (nodes, cells) = (block.nodes, block.cells);
        self.scaffold(0, &format!("        Drawing.open(sharpB{number}, \"{html}\", {nodes}, {cells});\n"));
        for step in block.steps {
            // A package runs in the browser alone, so the first HTML leaves out what needs one.
            let (may_lack, otherwise) = match (self.lacks_packages, &step) {
                (true, Step::Text { cell, node, .. } | Step::Joined { cell, node, .. }) => {
                    (true, format!("Drawing.text(sharpB{number}, {cell}, {node}, \"\"); "))
                }
                (
                    true,
                    Step::If { cell, node, .. }
                    | Step::For { cell, node, .. }
                    | Step::Match { cell, node, .. }
                    | Step::Html { cell, node, .. }
                    | Step::Component { cell, node, .. },
                ) => (true, format!("Drawing.branch(sharpB{number}, {cell}, {node}, -1); ")),
                (true, Step::Attribute { .. } | Step::Bind { .. } | Step::Script { .. }) => (true, String::new()),
                _ => (false, String::new()),
            };
            if may_lack {
                self.scaffold(0, "        try {\n");
            }
            self.step(step, number);
            if may_lack {
                self.scaffold(0, &format!("        }} catch (PackageException) {{ {otherwise}}}\n"));
            }
        }
    }

    /// Adds the nodes to the block. In a component of JavaScript's, `boxed`, each element and each component of PHP#'s
    /// stands in a `sharp-box`, which its framework draws a place for.
    fn collect<'nodes>(&self, children: &[Child<'nodes>], block: &mut Block<'nodes>, inside: bool, boxed: bool) {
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
                    let (cell, node) = block.boxed(boxed);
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
                    block.steps.push(Step::If { boxed, branches, otherwise, at: *at, cell, node });
                }
                Node::For { at, header, body } => {
                    let (cell, node) = block.place();
                    block.steps.push(Step::For { boxed, at: *at, header: *header, body, cell, node });
                }
                Node::Match { at, subject, arms } => {
                    let (cell, node) = block.place();
                    block.steps.push(Step::Match { boxed, at: *at, subject: *subject, arms, cell, node });
                }
                Node::Await { at, name, call, body, loading, failed } => {
                    let (cell, node) = block.place();
                    // The cell after the place's own holds what waits.
                    block.cells += 1;
                    let bodies = [Some(&**body), loading.as_deref(), failed.as_deref()];
                    block.steps.push(Step::Await { boxed, at: *at, name: *name, call: *call, bodies, cell, node });
                }
                Node::Element(element) => self.collect_element(element, block, boxed),
                Node::Code(_) | Node::Import(_) | Node::Inject { .. } | Node::RenderMode => {}
                Node::Problem { at, message } => {
                    block.steps.push(Step::Problem { at: *at, message: message.clone() });
                }
            }
        }
    }

    fn collect_element<'nodes>(&self, element: &'nodes Element, block: &mut Block<'nodes>, boxed: bool) {
        let name = String::from_utf8_lossy(&self.source[element.name.0..element.name.1]).into_owned();
        let (holder, member) = name.split_once('.').map_or((&*name, ""), |(holder, _)| (holder, &name[holder.len()..]));
        if let Some(import) = self.scripts.iter().find(|import| script::short(import) == holder) {
            let (cell, node) = block.place();
            block.steps.push(Step::Script { element, import: format!("{import}{member}"), cell, node });
            return;
        }
        if name.starts_with(|first: char| first.is_ascii_uppercase()) {
            let (cell, node) = block.boxed(boxed);
            // The cell before the place's own holds the component itself.
            block.cells += 1;
            block.steps.push(Step::Component { element, name, cell, node });
            return;
        }
        if boxed {
            block.html.extend_from_slice(BOX);
        }
        let changes = element.attributes.iter().any(|attribute| self.changes(attribute));
        block.html.extend_from_slice(format!("<{name}").as_bytes());
        let node = if changes {
            block.html.extend_from_slice(&[b' ', MARK]);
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
        if PLAIN.contains(&&*name) && element.children.iter().any(|child| !matches!(child, Node::Text(_))) {
            block.html.extend_from_slice(ALONE);
            let (cell, node) = (block.cell(), block.node());
            block.steps.push(Step::Joined { children: &element.children, cell, node });
            block.html.extend_from_slice(format!("</{name}>").as_bytes());
        } else if !element_is_void(&name) {
            self.collect(&spaced(self.source, &element.children, name.as_bytes()), block, true, false);
            if name == "head" && self.side == Some(Side::Server) {
                block.html.extend_from_slice(FILES);
            }
            block.html.extend_from_slice(format!("</{name}>").as_bytes());
        }
        if boxed {
            block.html.extend_from_slice(BOX_END);
        }
    }

    /// Adds what is wrong with each element of `nodes`, which stand in the elements of `above`, and with its attributes.
    fn misuses(&self, nodes: &[Node], above: &mut Vec<String>, wrong: &mut Vec<(usize, String)>) {
        for node in nodes {
            let element = match node {
                Node::If { branches, otherwise, .. } => {
                    branches.iter().for_each(|(_, body)| self.misuses(body, above, wrong));
                    self.misuses(otherwise.as_deref().unwrap_or_default(), above, wrong);
                    continue;
                }
                Node::For { body, .. } => {
                    self.misuses(body, above, wrong);
                    continue;
                }
                Node::Match { arms, .. } => {
                    arms.iter().for_each(|(_, body)| self.misuses(body, above, wrong));
                    continue;
                }
                Node::Await { body, loading, failed, .. } => {
                    for body in [Some(body), loading.as_ref(), failed.as_ref()].into_iter().flatten() {
                        self.misuses(body, above, wrong);
                    }
                    continue;
                }
                Node::Element(element) => element,
                _ => continue,
            };
            let name = String::from_utf8_lossy(&self.source[element.name.0..element.name.1]).into_owned();
            // A component shows its content where its own view says.
            if name.starts_with(|first: char| first.is_ascii_uppercase()) {
                self.misuses(&element.children, &mut Vec::new(), wrong);
                continue;
            }
            if let Some(told) = wrong_element(&name) {
                wrong.push((element.at, told));
            } else {
                wrong.extend(misplaced(&name, above).map(|told| (element.at, told)));
                for attribute in &element.attributes {
                    let written =
                        String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
                    let told = match written.strip_prefix("@on") {
                        Some(event) => wrong_event(&name, event),
                        None if matches!(&*written, "@key" | "@bind" | "@attach") => None,
                        None => attribute_kind(&name, &written).is_none().then(|| wrong_attribute(&name, &written)),
                    };
                    wrong.extend(told.map(|told| (attribute.name.0, told)));
                }
            }
            above.push(name);
            self.misuses(&element.children, above, wrong);
            above.pop();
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
            block.steps.push(Step::Bind { value, checked, chosen: element == "select", cell, node });
            return;
        }
        if name == "@attach" {
            let Value::Expression(value) = attribute.value else {
                return problem(
                    "`@attach` takes the function the element is given to, as `@attach=@this.draw`.".into(),
                );
            };
            let cell = block.cell();
            block.steps.push(Step::Attach { value, cell, node });
            return;
        }
        if name == "@key" {
            return;
        }
        // [`Self::misuses`] says what is wrong with it.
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
                let kind = kind_taking(kind, &self.source[value.0..value.1]);
                let cell = block.cell();
                block.steps.push(Step::Attribute { kind, name, value, cell, node });
            }
        }
    }

    fn step(&mut self, step: Step<'_>, number: usize) {
        match step {
            Step::Text { value: (start, end), cell, node } => {
                self.scaffold(start, &format!("        Drawing.text(sharpB{number}, {cell}, {node}, "));
                self.value(start, end);
                self.scaffold(end, ");\n");
            }
            Step::Joined { children, cell, node } => {
                let at = element_start(children);
                self.scaffold(at, &format!("        Drawing.text(sharpB{number}, {cell}, {node}, `"));
                for child in children {
                    match child {
                        Node::Text((start, end)) => {
                            let text = escape(&self.source[*start..*end]).replace('`', "\\`");
                            self.scaffold(*start, &text);
                        }
                        Node::Expression((start, end)) => {
                            self.scaffold(*start, "${");
                            self.value(*start, *end);
                            self.scaffold(*end, "}");
                        }
                        _ => self.error(at, "This element holds text alone: print a value in it with `@`.".into()),
                    }
                }
                self.scaffold(at, "`);\n");
            }
            Step::Html { value: (start, end), cell, node } => {
                self.scaffold(start, "        ");
                self.copy(start, end);
                self.scaffold(end, &format!(".drawAt(sharpB{number}, {cell}, {node});\n"));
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
                    &format!("        Drawing.{call}(sharpB{number}, {cell}, {node}, \"{name}\", {}", text.1),
                );
                self.value(start, end);
                self.scaffold(end, &format!("{after});\n"));
            }
            Step::Listen { event, value, cell, node }
                if event == "submit"
                    && let Some(sent) = self.sent(value) =>
            {
                self.submitted(value, &sent, (number, cell, node));
            }
            Step::Listen { event, value: (start, end), cell, node } => {
                // A method of the view's own runs on the view, and a parameter is the function itself.
                let method = self.source[start..end].strip_prefix(b"this.").is_some_and(|name| {
                    name.iter().all(|&byte| super::is_name_part(byte)) && !self.members.iter().any(|held| held == name)
                });
                let (before, after) = if method { ("() => ", "()") } else { ("", "") };
                self.scaffold(
                    start,
                    &format!("        Drawing.listen(sharpB{number}, {cell}, {node}, \"{event}\", {before}"),
                );
                self.copy(start, end);
                self.scaffold(end, &format!("{after});\n"));
            }
            Step::Attach { value: (start, end), cell, node } => {
                self.builders += 1;
                let run = self.builders;
                self.scaffold(start, "        ");
                // A method of the view's own is called on the view.
                let method = self.source[start..end].starts_with(b"this.");
                if !method {
                    self.scaffold(start, &format!("const sharpA{run} = "));
                    self.copy(start, end);
                    self.scaffold(end, ";\n        ");
                }
                self.scaffold(start, &format!("Packages.hear(sharpB{number}, {cell}, {node}, \"@attach\", () => {{ "));
                if method {
                    self.copy(start, end);
                } else {
                    self.scaffold(start, &format!("sharpA{run}"));
                }
                self.scaffold(end, "(Packages.argument<JsValue>(0)); });\n");
            }
            Step::Bind { value: (start, end), checked, chosen, cell, node } => {
                let (call, name) = if checked { ("flag", "checked") } else { ("attribute", "value") };
                let event = if checked || chosen { "change" } else { "input" };
                // A field holds text, so a member of another type is shown as it and read from it.
                let typed = !checked && !self.is_text(start, end);
                let (shown, close) = if typed { ("Drawing.shown(", ")") } else { ("", "") };
                self.scaffold(
                    start,
                    &format!("        Drawing.{call}(sharpB{number}, {cell}, {node}, \"{name}\", {shown}"),
                );
                self.value(start, end);
                self.scaffold(
                    end,
                    &format!(
                        "{close});\n        Drawing.listen(sharpB{number}, {}, {node}, \"{event}\", () => {{ ",
                        cell + 1
                    ),
                );
                self.copy(start, end);
                if typed {
                    self.scaffold(end, " = Drawing.typed(");
                    self.copy(start, end);
                    self.scaffold(end, "); });\n");
                    return;
                }
                let read = if checked { "Drawing.event(\"checked\") == \"true\"" } else { "Drawing.event(\"value\")" };
                self.scaffold(end, &format!(" = {read}; }});\n"));
            }
            Step::If { boxed, branches, otherwise, at, cell, node } => {
                let parent = if boxed { TAG } else { b"div" };
                for (index, ((start, end), body)) in branches.iter().enumerate() {
                    self.scaffold(at, if index == 0 { "        if (" } else { " else if (" });
                    self.value(*start, *end);
                    self.scaffold(*end, ") {\n");
                    self.inner(at, body, parent, (number, cell, node), index);
                    self.scaffold(at, "        }");
                }
                self.scaffold(at, " else {\n");
                match otherwise {
                    Some(body) => self.inner(at, body, parent, (number, cell, node), branches.len()),
                    None => {
                        self.scaffold(at, &format!("        Drawing.branch(sharpB{number}, {cell}, {node}, -1);\n"));
                    }
                }
                self.scaffold(at, "        }\n");
            }
            Step::For { boxed, at, header, body, cell, node } => {
                self.rows(at, header, (body, boxed), (number, cell, node));
            }
            Step::Await { boxed, at, name, call, bodies, cell, node } => {
                self.waited(at, (name, call), bodies, if boxed { TAG } else { b"div" }, (number, cell, node));
            }
            Step::Match { boxed, at, subject, arms, cell, node } => {
                let parent = if boxed { TAG } else { b"div" };
                self.scaffold(at, "        match (");
                self.value(subject.0, subject.1);
                self.scaffold(subject.1, ") {\n");
                for (index, ((start, end), body)) in arms.iter().enumerate() {
                    self.scaffold(*start, "            ");
                    self.copy(*start, *end);
                    self.scaffold(*end, " => {\n");
                    self.inner(at, body, parent, (number, cell, node), index);
                    self.scaffold(*end, "            },\n");
                }
                self.scaffold(at, "        }\n");
            }
            Step::Component { element, name, cell, node } => self.held(element, &name, (number, cell, node)),
            Step::Script { element, import, cell, node } => self.script(element, import, (number, cell, node)),
            Step::Problem { at, message } => self.error(at, message),
        }
    }

    /// Whether the expression names a member that the view's `@code` declares a `string`.
    fn is_text(&self, start: usize, end: usize) -> bool {
        let Some(name) = self.source[start..end].trim_ascii().strip_prefix(b"this.") else { return false };
        let declared = [b"string ", name].concat();
        let code = &self.source[self.code.0..self.code.1];

        code.windows(declared.len()).enumerate().any(|(at, word)| {
            *word == *declared
                && !code.get(at + declared.len()).is_some_and(|&byte| super::is_name_part(byte))
                && !at.checked_sub(1).is_some_and(|before| super::is_name_part(code[before]))
        })
    }

    /// Opens the block of a place, and gives the number of the local that holds it.
    fn branch(&mut self, at: usize, outer: usize, cell: usize, node: usize, branch: usize) -> usize {
        self.builders += 1;
        let inner = self.builders;
        self.scaffold(
            at,
            &format!("        const sharpB{inner} = Drawing.branch(sharpB{outer}, {cell}, {node}, {branch});\n"),
        );

        inner
    }

    fn inner(
        &mut self,
        at: usize,
        body: &[Node],
        parent: &[u8],
        (outer, cell, node): (usize, usize, usize),
        branch: usize,
    ) {
        let inner = self.branch(at, outer, cell, node, branch);
        self.block(body, parent, inner);
        self.scaffold(at, &format!("        Drawing.place(sharpB{inner});\n"));
    }

    /// What the function a form's `@onsubmit` names takes, and whether it waits, or none where it takes nothing.
    fn sent(&self, (start, end): Range) -> Option<Sent> {
        let written = &self.source[start..end];
        let (head, from) = match written.strip_prefix(b"this.") {
            Some(name) if name.iter().all(|&byte| super::is_name_part(byte)) => {
                // The method of the view's that is declared with the name.
                let (code, last) = self.code;
                let declared = (code..last.saturating_sub(name.len())).find(|&at| {
                    self.source[at..].starts_with(name)
                        && self.source[at - 1].is_ascii_whitespace()
                        && self.source.get(at + name.len()) == Some(&b'(')
                })?;
                let line =
                    self.source[..declared].iter().rposition(|byte| matches!(byte, b'\n' | b';' | b'}' | b'{'))?;

                (&self.source[line + 1..declared], declared + name.len())
            }
            Some(_) => return None,
            None => {
                let open = written.iter().position(|&byte| byte == b'(')?;

                (&written[..open], start + open)
            }
        };
        let parser = Parser { source: self.source, position: 0, block_depth: 0, problems: Vec::new() };
        let close = parser.balanced(from)?;
        let (name, _) = named(self.source, from + 1, close);
        let kind = self.source[from + 1..name.0].trim_ascii();

        (!kind.is_empty()).then(|| Sent { kind: kind.to_vec(), waits: contains(head, b"async") })
    }

    /// Hears a form that is sent: its function gets what the fields hold, once all of them hold what it takes.
    fn submitted(&mut self, (start, end): Range, sent: &Sent, (number, cell, node): (usize, usize, usize)) {
        let kind = String::from_utf8_lossy(&sent.kind).into_owned();
        let (starts, waits) = if sent.waits { ("async ", "await ") } else { ("", "") };
        self.scaffold(
            start,
            &format!(
                "        Drawing.listen(sharpB{number}, {cell}, {node}, \"submit\", {starts}() => {{ if (Drawing.form<{kind}>() is {kind} sharpGiven) {{ "
            ),
        );
        let method = self.source[start..end].starts_with(b"this.");
        self.scaffold(start, if method { waits } else { "const sharpRun = " });
        self.copy(start, end);
        let run = if method { String::new() } else { format!("; {waits}sharpRun") };
        self.scaffold(end, &format!("{run}(sharpGiven); }} }});\n"));
    }

    /// Draws what an `@await` shows now: what its call asks with says when the call is made again.
    fn waited(
        &mut self,
        at: usize,
        (name, (start, end)): (Range, Range),
        [came, loading, failed]: [Option<&[Node]>; 3],
        parent: &[u8],
        place: (usize, usize, usize),
    ) {
        let (outer, cell, node) = place;
        self.builders += 1;
        let waiting = format!("sharpW{}", self.builders);
        let end = trimmed_end(self.source, end);
        let parser = Parser { source: self.source, position: 0, block_depth: 0, problems: Vec::new() };
        let asked = self.asked_remote((start, end));
        let given = (start..end).find(|&at| self.source[at] == b'(' && parser.balanced(at) == Some(end - 1));
        let given = given.map_or((end, end), |open| (open + 1, end - 1));
        let (call, question) = (format!("sharpC{}", self.builders), format!("sharpQ{}", self.builders));
        self.scaffold(at, &format!("        const {call} = () => "));
        self.copy(start, end);
        if self.side == Some(Side::Server) {
            self.answered(at, &asked, given, (outer, cell), [&waiting, &call, &question]);
        } else {
            self.scaffold(
            at,
            &format!(
                ";\n        const {waiting} = Drawing.wait(sharpB{outer}, {}, {call});\n        const {question} = {waiting}.next(",
                cell + 1
            ),
        );
            if self.source[given.0..given.1].trim_ascii().is_empty() {
                self.scaffold(at, "\"\"");
            } else {
                self.scaffold(at, "Json.encode([");
                self.value(given.0, given.1);
                self.scaffold(at, "])");
            }
            // What fails is thrown on, so the browser's console says why.
            self.scaffold(
            at,
            &format!(
                ");\n        if ({question} > 0) {{\n            Drawing.read(async () => {{ try {{ {waiting}.take({question}, await {call}()); }} catch (Throwable sharpThrown) {{ {waiting}.fail({question}); throw sharpThrown; }} }});\n        }}\n        "
            ),
        );
        }
        if let Some(body) = failed {
            self.scaffold(at, &format!("if ({waiting}.failed) {{\n"));
            self.inner(at, body, parent, place, 2);
            self.scaffold(at, "        } else ");
        }
        self.scaffold(at, &format!("if ({waiting}.came) {{\n        const "));
        self.copy(name.0, name.1);
        self.scaffold(at, &format!(" = {waiting}.value;\n"));
        self.inner(at, came.unwrap_or_default(), parent, place, 0);
        self.scaffold(at, "        } else {\n");
        match loading {
            Some(body) => self.inner(at, body, parent, place, 1),
            None => self.scaffold(at, &format!("        Drawing.branch(sharpB{outer}, {cell}, {node}, -1);\n")),
        }
        self.scaffold(at, "        }\n");
    }

    /// The name a page sends with the call of an injected class's method, or none for any other call.
    fn asked_remote(&self, (start, end): Range) -> Option<String> {
        let rest = self.source[start..end].strip_prefix(b"this.")?;
        let name_end = rest.iter().position(|&byte| !super::is_name_part(byte))?;
        let (_, class) = self.served.iter().find(|(name, _)| *name == rest[..name_end])?;
        let method = rest[name_end..].strip_prefix(b".")?;
        let length = method.iter().position(|&byte| !super::is_name_part(byte))?;
        let open = start + b"this.".len() + name_end + 1 + length;
        let parser = Parser { source: self.source, position: 0, block_depth: 0, problems: Vec::new() };

        (self.source[open] == b'(' && parser.balanced(open) == Some(end - 1))
            .then(|| format!("{class}/{}", String::from_utf8_lossy(&method[..length])))
    }

    /// Asks the app's own class for what an `@await` shows, so the page goes out with it. The browser asks for what any
    /// other call gives, and for what fails here.
    fn answered(
        &mut self,
        at: usize,
        asked: &Option<String>,
        given: Range,
        (outer, cell): (usize, usize),
        [waiting, call, question]: [&str; 3],
    ) {
        let Some(asked) = asked else {
            self.scaffold(
                at,
                &format!(";\n        const {waiting} = Drawing.wait(sharpB{outer}, {}, {call});\n        ", cell + 1),
            );
            return;
        };
        self.scaffold(at, &format!(";\n        const {question} = \"{asked} \" + "));
        if self.source[given.0..given.1].trim_ascii().is_empty() {
            self.scaffold(at, "\"[]\"");
        } else {
            self.scaffold(at, "RemoteCall.answer([");
            self.value(given.0, given.1);
            self.scaffold(at, "])");
        }
        self.scaffold(
            at,
            &format!(
                ";\n        const {waiting} = Drawing.asked({question}, {call});\n        const {waiting}Asks = {waiting}.next({question});\n        if ({waiting}Asks > 0) {{\n            Drawing.read(async () => {{ try {{ const sharpAnswer = await {call}(); {waiting}.take({waiting}Asks, sharpAnswer); Drawing.answer({question}, sharpAnswer); }} catch (Throwable) {{}} return true; }});\n        }}\n        "
            ),
        );
    }

    fn rows(
        &mut self,
        at: usize,
        header: Range,
        (body, boxed): (&[Node], bool),
        (outer, cell, node): (usize, usize, usize),
    ) {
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
        // The list is worked out before the rows start, so nothing of them stands where it needs a package.
        let list = self.source[header.0..header.1].windows(4).position(|word| word == b" of ");
        let list = list.filter(|_| self.lacks_packages).map(|found| header.0 + found + 4);
        if let Some(start) = list {
            self.scaffold(at, &format!("        const sharpL{inner} = "));
            self.value(start, header.1);
            self.scaffold(at, ";\n");
        }
        self.scaffold(
            at,
            &format!("        const sharpR{inner} = Drawing.rows(sharpB{outer}, {cell}, {node});\n        for ("),
        );
        match list {
            Some(start) => {
                self.copy(header.0, start);
                self.scaffold(start, &format!("sharpL{inner}"));
            }
            None => self.value(header.0, header.1),
        }
        self.scaffold(header.1, &format!(") {{\n        const sharpB{inner} = Drawing.row(sharpR{inner}, "));
        self.copy(start, end);
        self.scaffold(end, ");\n");
        self.block(body, if boxed { TAG } else { b"tbody" }, inner);
        self.scaffold(at, &format!("        }}\n        Drawing.endRows(sharpR{inner});\n"));
    }

    /// Draws the component of a tag, which is one object for as long as its place is there. Each value it takes is
    /// worked out once, and given to the object whether it is made now or was made before.
    fn held(&mut self, element: &Element, name: &str, (outer, cell, node): (usize, usize, usize)) {
        let at = element.at;
        let children = spaced(self.source, &element.children, b"div");
        self.builders += 1;
        let inner = self.builders;
        let held = cell + 1;
        let mut given = Vec::new();
        for attribute in &element.attributes {
            let written = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
            if written == "@key" {
                continue;
            }
            if !written.trim_start_matches('@').bytes().all(super::is_name_part) {
                self.error(
                    attribute.name.0,
                    format!("`{written}` is no name of a parameter of `{name}`. Only an element and a package's component take it."),
                );
                continue;
            }
            let value = format!("sharpA{inner}X{}", given.len());
            self.scaffold(attribute.name.0, &format!("        const {value} = "));
            match attribute.value {
                Value::None => self.scaffold(attribute.name.1, "true"),
                Value::Literal((start, end)) => {
                    let text = escape(&self.source[start..end]);
                    self.scaffold(start, &format!("\"{text}\""));
                }
                Value::Expression((start, end)) => self.value(start, end),
            }
            self.scaffold(attribute.name.1, ";\n");
            given.push((attribute.name.0, written.trim_start_matches('@').to_owned(), value));
        }
        if !children.is_empty() {
            self.builders += 1;
            let child = self.builders;
            self.scaffold(at, &format!("        const sharpH{inner} = Html.drawn((int sharpB{child}) => {{\n"));
            self.block(&element.children, b"div", child);
            self.scaffold(at, "        });\n");
            given.push((at, "content".to_owned(), format!("sharpH{inner}")));
        }
        self.scaffold(
            at,
            &format!("        const sharpC{inner} = Drawing.view(sharpB{outer}, {held}, () => new {name}("),
        );
        for (at, name, value) in &given {
            self.scaffold(*at, &format!("{name}: {value}, "));
        }
        self.scaffold(at, "));\n");
        if !given.is_empty() {
            self.scaffold(at, &format!("        sharpC{inner}.sharpTake("));
            for (at, name, value) in &given {
                self.scaffold(*at, &format!("{name}: {value}, "));
            }
            self.scaffold(at, ");\n");
        }
        self.branch(at, outer, cell, node, 0);
        let block = self.builders;
        self.scaffold(
            at,
            &format!("        sharpC{inner}.sharpDraw(sharpB{block});\n        Drawing.place(sharpB{block});\n"),
        );
    }

    /// Draws a component of JavaScript's, with the class `sharp` writes for what the tag gives it: each value in the
    /// order of their names, and each run of markup under the name its `slot` says, or `children`.
    fn script(&mut self, element: &Element, import: String, (outer, cell, node): (usize, usize, usize)) {
        enum Value_<'element> {
            Attribute(&'element Attr),
            Markup(Vec<&'element Node>),
        }
        let at = element.at;
        let mut given: Vec<(String, Given, Value_<'_>)> = Vec::new();
        for attribute in &element.attributes {
            let name = String::from_utf8_lossy(&self.source[attribute.name.0..attribute.name.1]).into_owned();
            if matches!(&*name, "@key" | "slot") {
                continue;
            }
            if let (Some(bound), Value::Expression(_)) = (name.strip_prefix("@bind"), &attribute.value) {
                let name = bound.strip_prefix(':').unwrap_or("value").to_owned();
                given.push((name, Given::Bound, Value_::Attribute(attribute)));
                continue;
            }
            if let Some(event) = name.strip_prefix('@') {
                self.error(
                    attribute.name.0,
                    format!("A component of JavaScript's takes `{event}` by its own name, without `@`."),
                );
                continue;
            }
            let kind = match attribute.value {
                Value::None => Given::Flag,
                Value::Literal((start, end)) => {
                    Given::Text(String::from_utf8_lossy(&self.source[start..end]).into_owned())
                }
                Value::Expression((start, end)) => {
                    let code = &self.source[self.code.0..self.code.1];
                    script::parameters(&self.source[start..end], code)
                        .map_or(Given::Value, |(count, waits)| Given::Function(count, waits))
                }
            };
            given.push((name, kind, Value_::Attribute(attribute)));
        }
        for child in &element.children {
            if matches!(child, Node::Text((start, end)) if self.source[*start..*end].trim_ascii().is_empty()) {
                // White space of its own is part of the markup around it alone.
                if let Some((_, _, Value_::Markup(nodes))) = given.last_mut() {
                    nodes.push(child);
                }
                continue;
            }
            let name = self.slot(child);
            match given.iter_mut().find(|(held, ..)| *held == name) {
                Some((_, _, Value_::Markup(nodes))) => nodes.push(child),
                _ => given.push((name, Given::Html, Value_::Markup(vec![child]))),
            }
        }
        given.sort_by(|(one, ..), (two, ..)| one.cmp(two));
        let signature: Vec<(String, Given)> =
            given.iter().map(|(name, kind, _)| (name.clone(), kind.clone())).collect();
        let class = script::class_of(script::short(&import), &signature);

        self.branch(at, outer, cell, node, 0);
        let block = self.builders;
        self.scaffold(at, &format!("        {class}.draw(sharpB{block}"));
        for (_, kind, value) in given {
            self.scaffold(at, ", ");
            match value {
                Value_::Attribute(attribute) => match attribute.value {
                    Value::None => self.scaffold(attribute.name.0, "true"),
                    Value::Literal((start, end)) => {
                        let text = escape(&self.source[start..end]);
                        self.scaffold(start, &format!("\"{text}\""));
                    }
                    Value::Expression((start, end)) => {
                        self.value(start, end);
                        if kind == Given::Bound {
                            self.scaffold(end, ", given => { ");
                            self.copy(start, end);
                            self.scaffold(end, " = given; }");
                        }
                    }
                },
                Value_::Markup(nodes) => {
                    self.builders += 1;
                    let child = self.builders;
                    self.scaffold(at, &format!("Html.drawn((int sharpB{child}) => {{\n"));
                    self.boxed_block(&nodes, child);
                    self.scaffold(at, "        })");
                }
            }
        }
        self.scaffold(at, &format!(");\n        Drawing.place(sharpB{block});\n"));
        self.tags.push(Tag { import, class, given: signature, at });
    }

    /// The name a child of a component of JavaScript's is given under.
    fn slot(&self, child: &Node) -> String {
        let Node::Element(element) = child else { return "children".into() };
        let named = element.attributes.iter().find_map(|attribute| match attribute.value {
            Value::Literal((start, end)) if self.source[attribute.name.0..attribute.name.1] == *b"slot" => {
                Some(String::from_utf8_lossy(&self.source[start..end]).into_owned())
            }
            _ => None,
        });

        named.unwrap_or_else(|| "children".into())
    }

    /// Whether the expression gives `Html`, which its text says: a parameter of that type, or a call of its class.
    fn is_html(&self, (start, end): Range) -> bool {
        let written = self.source[start..end].trim_ascii();

        written.starts_with(b"Html.")
            || written.strip_prefix(b"this.").is_some_and(|name| self.html_members.iter().any(|member| member == name))
    }
}

fn element_start(children: &[Node]) -> usize {
    match children.first() {
        Some(Node::Text((start, _)) | Node::Expression((start, _))) => *start,
        _ => 0,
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
fn spaced<'nodes>(source: &[u8], nodes: impl IntoIterator<Item = &'nodes Node>, parent: &[u8]) -> Vec<Child<'nodes>> {
    let nodes = nodes.into_iter();
    if LOOSE.contains(&parent) {
        return nodes.map(Child::Node).collect();
    }
    let shown: Vec<&Node> = nodes
        .filter(|node| !matches!(node, Node::Code(_) | Node::Import(_) | Node::Inject { .. } | Node::RenderMode))
        .collect();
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
        // JSX keeps no white space that holds the end of a line.
        let (start, end) = if parent == TAG { within_lines(source, *start, *end) } else { (*start, *end) };
        for &byte in &source[start..end] {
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

/// The text from `start` to `end` without the white space it starts or ends with, where that holds the end of a line.
fn within_lines(source: &[u8], start: usize, end: usize) -> Range {
    let text = &source[start..end];
    let before = text.len() - text.trim_ascii_start().len();
    let after = text.trim_ascii_end().len();
    let start = if text[..before].contains(&b'\n') { start + before } else { start };
    let end = if text[after.min(text.len())..].contains(&b'\n') { end - (text.len() - after) } else { end };

    (start, end.max(start))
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

/// The type and the name of the property the member is, where it is the view's own and works its value out.
fn derived(source: &[u8], (start, end): Range) -> Option<(&[u8], &[u8])> {
    let head = source[start..end].iter().position(|byte| matches!(byte, b'{' | b'=' | b'(' | b';' | b'['))? + start;
    let body = source[head..end].trim_ascii();
    let getter = body.strip_prefix(b"{").map(<[u8]>::trim_ascii_start).and_then(|body| body.strip_prefix(b"get"));
    let works = body.starts_with(b"=>")
        || getter.is_some_and(|getter| {
            getter.trim_ascii_start().starts_with(b"{") || getter.trim_ascii_start().starts_with(b"=>")
        });
    let (name, _) = named(source, start, head);
    let kind = source[type_start(source, start, head)..name.0].trim_ascii();

    // A value that may be null says nothing of whether it was worked out.
    (works && !kind.is_empty() && !kind.ends_with(b"?") && !kind.starts_with(b"static"))
        .then(|| (kind, &source[name.0..name.1]))
}

/// The name with a capital first letter, as it goes on after another word.
fn capital(name: &[u8]) -> String {
    let mut name = String::from_utf8_lossy(name).into_owned();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }

    name
}

fn contains(source: &[u8], word: &[u8]) -> bool {
    source.windows(word.len()).any(|held| held == word)
}

/// Where the white space before `end` starts.
fn trimmed_end(source: &[u8], mut end: usize) -> usize {
    while end > 0 && source[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    end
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

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(source: &str, packages: &[&str]) -> Lowered {
        let scripts = Scripts::new(packages.iter().copied(), std::iter::empty());

        lower_drawn(source.as_bytes(), "Shop", Some("App"), Side::Browser, &scripts)
    }

    fn text(lowered: &Lowered) -> String {
        String::from_utf8_lossy(&lowered.text).into_owned()
    }

    #[test]
    fn a_drawing_reaches_each_node_that_changes() {
        let text = text(&drawn(
            "@rendermode InteractiveWebAssembly\n<p class=@this.kind>Hello @this.name</p><button @onclick=@this.more>More</button>\n\n@code {\n    private string name = \"Ada\";\n}",
            &[],
        ));

        for call in [
            "Drawing.attribute(sharpB0, 0, 0, \"class\", `${this.kind}`);",
            "Drawing.text(sharpB0, 1, 1, this.name);",
            "Drawing.listen(sharpB0, 2, 2, \"click\", () => this.more());",
        ] {
            assert!(text.contains(call), "{call} is not in\n{text}");
        }
    }

    #[test]
    fn a_property_read_twice_is_worked_out_once() {
        let text = text(&drawn(
            "<p>@this.found.count() of @this.found.count()</p><b @onclick=@(() => this.show(this.found))>@this.one</b>\n\n@code {\n    private List<int> found => this.all.filter(one => one > 2);\n    private int one => 1;\n}",
            &[],
        ));

        assert!(text.contains("private List<int> sharpOnceFound() => this.sharpKeptFound ??= this.found;"), "{text}");
        assert!(text.contains("this.sharpOnceFound().count()"), "{text}");
        assert!(text.contains("() => this.show(this.found)"), "a handler reads it when it runs:\n{text}");
        assert!(!text.contains("sharpOnceOne"), "it is read once:\n{text}");
    }

    #[test]
    fn a_member_of_a_package_is_a_tag() {
        let lowered = drawn(
            "@import RadixUi.Tabs;\n<Tabs.Root defaultValue=\"one\"><Tabs.List></Tabs.List></Tabs.Root>",
            &["radix-ui"],
        );
        let imports: Vec<&str> = lowered.tags.iter().map(|tag| tag.import.as_str()).collect();

        assert!(lowered.errors.is_empty());
        assert_eq!(imports, ["RadixUi.Tabs.List", "RadixUi.Tabs.Root"]);
    }

    #[test]
    fn a_field_shows_and_reads_a_member_of_any_type() {
        let text = text(&drawn(
            "<input @bind=@this.name /><input @bind=@this.age />\n\n@code {\n    private string name = \"\";\n    private int age = 1;\n}",
            &[],
        ));

        assert!(text.contains("\"value\", this.name);"), "{text}");
        assert!(text.contains("this.name = Drawing.event(\"value\");"), "{text}");
        assert!(text.contains("\"value\", Drawing.shown(this.age));"), "{text}");
        assert!(text.contains("this.age = Drawing.typed(this.age);"), "{text}");
    }

    #[test]
    fn an_element_is_given_to_a_function() {
        let text = text(&drawn("<canvas @attach=@this.chart></canvas>", &[]));

        assert!(text.contains("import Sharp.Web.JsValue;"), "{text}");
        assert!(text.contains("\"@attach\", () => { this.chart(Packages.argument<JsValue>(0)); });"), "{text}");
    }

    #[test]
    fn a_view_a_function_gives_is_shown() {
        let source = b"<Table cell=@((Row row) => new PriceCell(row: row)) />";

        assert_eq!(shown_components(source), [b"Table".to_vec(), b"PriceCell".to_vec()]);
    }

    #[test]
    fn a_page_says_first_that_it_runs_in_the_browser() {
        assert!(runs_in_browser(b"@rendermode InteractiveWebAssembly\n<p>x</p>"));
        assert!(runs_in_browser(b"@* app/Web/CartPage.sharphtml *@\n@rendermode InteractiveWebAssembly\n"));
        assert!(!runs_in_browser(b"<p>@rendermode</p>"));
    }

    #[test]
    fn an_await_asks_again_by_what_its_call_is_given() {
        let text = text(&drawn(
            "@await (const found = this.desk.search(this.text, 3)) {<p>@found</p>} loading {<i>Wait</i>} catch {<b>No</b>}",
            &[],
        ));

        for part in [
            "const sharpC1 = () => this.desk.search(this.text, 3);",
            "sharpW1.next(Json.encode([this.text, 3]));",
            ".failed) {",
            ".came) {\n        const found = sharpW1.value;",
        ] {
            assert!(text.contains(part), "{part} is not in\n{text}");
        }
        assert!(
            drawn("@await (this.desk.all()) {<p>x</p>}", &[])
                .errors
                .iter()
                .any(|error| error.message.contains("names what a call gives"))
        );
    }

    #[test]
    fn what_needs_a_package_is_left_out_on_the_server() {
        let titles: &[u8] = b"namespace App;\n\nimport LodashEs;\n\nclass Titles\n{\n    string shown() => LodashEs.startCase(\"a\");\n}\n";
        let scripts = Scripts::new(["lodash-es"].into_iter(), std::iter::empty());
        let scripts = scripts.with_callers(&[("Titles".to_owned(), titles)]);
        let drawn = |source: &str, side| text(&lower_drawn(source.as_bytes(), "Shop", Some("App"), side, &scripts));
        let view = "<p>@new Titles().shown()</p>";

        assert!(
            drawn(view, Side::Server).contains("} catch (PackageException) { Drawing.text(sharpB0, 0, 0, \"\"); }")
        );
        assert!(!drawn(view, Side::Browser).contains("PackageException"));
        assert!(!drawn("<p>@this.name</p>", Side::Server).contains("PackageException"));
    }

    #[test]
    fn a_component_of_the_view_s_own_namespace_needs_no_import() {
        let scripts = Scripts::new(std::iter::empty(), ["app/Report/Note.svelte".to_owned()].into_iter());
        let tags = |namespace| script_tags(b"<Note title=\"a\" />", Some(namespace), &scripts);

        assert_eq!(tags("App.Report").first().map(|tag| tag.import.as_str()), Some("App.Report.Note"));
        assert!(tags("App.Orders").is_empty());
    }

    #[test]
    fn a_form_gives_its_function_what_the_fields_hold() {
        let page = "<form @onsubmit=@this.add></form>\n\n@code {\n    private async void add(NewOrder order)\n    {\n        this.added(order);\n    }\n}";
        let text = text(&drawn(page, &[]));

        assert!(
            text.contains(
                "async () => { if (Drawing.form<NewOrder>() is NewOrder sharpGiven) { await this.add(sharpGiven); } });"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_class_that_is_not_the_server_s_is_one_object_for_the_tab() {
        let view = b"@rendermode InteractiveWebAssembly\n@inject Picked picked\n<p>@this.picked.count</p>";
        let scripts = Scripts::default();

        let browser = text(&lower_drawn(view, "Shop", Some("App"), Side::Browser, &scripts));
        let server = text(&lower_drawn(view, "Shop", Some("App"), Side::Server, &scripts));

        assert!(browser.contains("private Picked picked { get; } = Drawing.shared(() => new Picked());"), "{browser}");
        assert!(server.contains("private Picked picked { get; } = new Picked();"), "{server}");
    }

    #[test]
    fn a_row_without_a_key_is_an_error() {
        let lowered = drawn("@for (const row of this.rows) {<p>@row</p>}", &[]);

        assert!(lowered.errors.iter().any(|error| error.message.contains("write `@key=@item.id`")));
    }
}
