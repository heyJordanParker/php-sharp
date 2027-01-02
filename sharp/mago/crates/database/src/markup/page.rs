//! The class of a view that the browser runs.
//!
//! Each part of the markup that stands or goes as one, the view itself, a branch of an `@if`, a row of a `@for`, is a
//! template: its HTML, and where in it the values go. The class draws by naming each template and then giving the value
//! of each place in it, in the order they stand, and the runtime changes what is another value than last time.
//!
//! A template is a string of three lines. The first holds how many of its nodes the program changes, its first and its
//! last, and then each place. The second is its structure, and the third its HTML. sharp/runtime's `browser/page.rs`
//! reads the first, and its `browser/page.js` the other two.

use std::fmt::Write;

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::Attr;
use super::Await;
use super::Components;
use super::Element;
use super::Node;
use super::Range;
use super::Value;
use super::accessors_are_get_init;
use super::elements;
use super::elements::Attribute;
use super::elements::attribute_kind;
use super::escape;
use super::member_end;
use super::split_default;

/// The type of a value a view prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Printed {
    String,
    Int,
    Bool,
    /// One of a closed set of values, each stored as a `string` or an `int`.
    Enum,
    Html,
    /// Any other, such as a `float` or a value of several types.
    Other,
}

/// The function an event calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    /// The class of the event it takes, if it takes it.
    pub takes: Option<String>,
    /// It is `async`.
    pub waits: bool,
    /// It gives a function, which runs when the element of an `@attach` leaves.
    pub gives: bool,
}

/// What the compiler knows of the expressions of a view, by the offset in the file each starts at.
#[derive(Debug, Default, Clone)]
pub struct Facts {
    pub printed: HashMap<usize, Printed>,
    /// The values that may be null, where an element has no such attribute.
    pub nullable: HashSet<usize>,
    pub handlers: HashMap<usize, Handler>,
    /// What each form is read as, by the place of the function that takes it.
    pub forms: HashMap<usize, Form>,
}

/// The type a form is read as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    /// The name of the type, without its namespace.
    pub name: String,
    /// Each field, and whether the type needs it.
    pub fields: Vec<(String, bool)>,
}

/// The class a view runs as in the browser.
#[derive(Debug)]
pub struct Drawn {
    pub source: Vec<u8>,
    /// The mistakes only the types of the view's values show, each with the bytes of the file it is about.
    pub problems: Vec<(std::ops::Range<usize>, String)>,
}

/// Writes at the end of a `String`, which never fails.
macro_rules! put {
    ($text:expr, $($written:tt)*) => {
        write!($text, $($written)*).unwrap_or_default()
    };
}

const IMPORTS: &str = "import Sharp.Browser.Dom;\nimport Sharp.Browser.Forms;\nimport Sharp.Browser.Loads;\nimport Sharp.Encoding.Json;\nimport Sharp.Net.Url;\nimport Sharp.Text.Component;\nimport Sharp.Text.Html;\n";

/// The source of the class.
pub(super) fn written(
    source: &[u8],
    class_name: &str,
    namespace: Option<&str>,
    nodes: &[Node],
    facts: &Facts,
    components: &Components,
) -> Drawn {
    let mut writer = Writer { source, facts, components, names: 0, problems: Vec::new() };
    let mut text = String::new();
    if let Some(namespace) = namespace.filter(|namespace| !namespace.is_empty()) {
        put!(text, "namespace {namespace};\n\n");
    }
    text += IMPORTS;
    for node in nodes {
        if let Node::Import(range) = node {
            let import = format!("import {};\n", writer.copied(*range));
            if !IMPORTS.contains(&import) {
                text += &import;
            }
        }
    }
    put!(text, "\npublic final class {class_name} : Component\n{{\n");
    let code = nodes.iter().find_map(|node| if let Node::Code(range) = node { Some(*range) } else { None });
    writer.members(code, class_name, &mut text);
    text += "\n    public void pageDraw()\n    {\n";
    let block = writer.block(nodes, false);
    put!(text, "        Dom.open({});\n{}        Dom.close();\n    }}\n}}\n", block.template(), block.code);

    Drawn { source: text.into_bytes(), problems: writer.problems }
}

/// A node of a template, as the structure writes it.
enum Shape {
    /// An element the program only passes.
    Element {
        numbered: bool,
        marked: bool,
        children: Vec<Self>,
    },
    /// Text of so many units of UTF-16.
    Text {
        units: usize,
        numbered: bool,
    },
    /// Text that is a value.
    Value,
    /// An empty text, which what stands before it goes before.
    End,
    Region,
}

/// A template while it is written.
struct Block {
    html: String,
    shape: Vec<Shape>,
    nodes: usize,
    places: Vec<String>,
    first: String,
    last: usize,
    /// The statements that give each place its value.
    code: String,
    /// The elements are SVG's.
    drawing: bool,
}

impl Block {
    fn number(&mut self) -> usize {
        self.nodes += 1;

        self.nodes - 1
    }

    fn place(&mut self, place: String) -> usize {
        self.places.push(place);

        self.places.len() - 1
    }

    /// The template as a string literal.
    fn template(&self) -> String {
        let mut text = format!("{} {} {}", self.nodes, self.first, self.last);
        for place in &self.places {
            text.push(' ');
            text += place;
        }
        text.push('\n');
        if self.drawing {
            text.push('S');
        }
        write_shape(&self.shape, true, &mut text);
        text.push('\n');
        text += &self.html;

        format!("\"{}\"", escape(text.as_bytes()))
    }
}

/// Writes the structure of sibling nodes. Past the last one the program uses, only those that stand in the page beside
/// other templates are named.
fn write_shape(shape: &[Shape], all: bool, text: &mut String) {
    let used = if all { shape.len() } else { shape.iter().rposition(is_used).map_or(0, |last| last + 1) };
    for node in &shape[..used] {
        match node {
            Shape::Element { numbered, marked, children } => {
                text.push('.');
                if *numbered {
                    text.push('=');
                }
                if *marked {
                    text.push('!');
                }
                if children.iter().any(is_used) {
                    text.push('(');
                    write_shape(children, false, text);
                    text.push(')');
                }
            }
            Shape::Text { units, numbered } => {
                put!(text, "#{units}");
                if *numbered {
                    text.push('=');
                }
            }
            Shape::Value => text.push('$'),
            Shape::End => text.push('~'),
            Shape::Region => text.push('@'),
        }
    }
}

fn is_used(shape: &Shape) -> bool {
    match shape {
        Shape::Element { numbered, children, .. } => *numbered || children.iter().any(is_used),
        Shape::Text { numbered, .. } => *numbered,
        Shape::Value | Shape::End | Shape::Region => true,
    }
}

/// What stands among siblings.
enum Item<'nodes> {
    Text(&'nodes [u8]),
    /// Text with values in it, which is one node of the page.
    Values(Vec<Part<'nodes>>),
    Element(&'nodes Element),
    Region(&'nodes Node),
}

enum Part<'nodes> {
    Text(&'nodes [u8]),
    Value(Range),
}

/// The inputs of a form.
#[derive(Default)]
struct Inputs {
    /// Where each name is written, and the field it names.
    named: Vec<(Range, String)>,
    /// A part of the form may hold others, which its own file or its caller writes.
    more: bool,
}

/// What takes the value of an attribute.
enum Target {
    /// The slot of a template.
    Slot(usize),
    /// The element that a component hands the attribute of the name on to.
    Handed(String),
}

impl Target {
    /// The call of the method of `Dom` that gives the value.
    fn call(&self, method: &str, value: &str) -> String {
        match self {
            Self::Slot(slot) => format!("Dom.{method}({slot}, {value})"),
            Self::Handed(name) => format!("Dom.hand{}(\"{name}\", {value})", super::capitalized(method)),
        }
    }

    fn none(&self) -> String {
        match self {
            Self::Slot(slot) => format!("Dom.noAttribute({slot})"),
            Self::Handed(name) => format!("Dom.handNone(\"{name}\")"),
        }
    }
}

struct Writer<'source> {
    problems: Vec<(std::ops::Range<usize>, String)>,
    components: &'source Components,
    source: &'source [u8],
    facts: &'source Facts,
    /// How many names the class's code has.
    names: usize,
}

impl Writer<'_> {
    fn copied(&self, (start, end): Range) -> String {
        String::from_utf8_lossy(&self.source[start..end]).into_owned()
    }

    fn name(&mut self, kind: &str) -> String {
        self.names += 1;

        format!("{kind}{}", self.names)
    }

    /// Where the expression starts, past the white space before it.
    fn start(&self, (start, end): Range) -> usize {
        let blank = self.source[start..end].iter().take_while(|byte| byte.is_ascii_whitespace()).count();

        start + blank
    }

    fn printed(&self, range: Range) -> Printed {
        self.facts.printed.get(&self.start(range)).copied().unwrap_or(Printed::Other)
    }

    /// The members of the `@code` block, and the method that draws the view in another: the one that stands there with
    /// the parameters of now, or a new one.
    fn members(&self, code: Option<Range>, class_name: &str, text: &mut String) {
        let mut parameters: Vec<(String, Option<String>)> = Vec::new();
        let (mut index, end) = code.unwrap_or_default();
        if super::takes_attributes(self.source) {
            parameters.push(("public Html? attributes { get; set; }".to_owned(), Some("null".to_owned())));
        }
        while index < end {
            if self.source[index].is_ascii_whitespace() {
                index += 1;
                continue;
            }
            let after = member_end(self.source, index, end);
            if let Some(declared) = self.source[index..after].strip_prefix(b"[Parameter]") {
                let begin = self.start((after - declared.len(), after));
                let (declaration, default) = split_default(self.source, begin, after);
                let mut written = self.copied((begin, declaration));
                if let Some(at) = super::keyword(written.as_bytes()) {
                    written.insert(at, '@');
                }
                if accessors_are_get_init(written.as_bytes())
                    && let Some(open) = written.rfind('{')
                {
                    written.truncate(open);
                    written += "{ get; set; }";
                }
                parameters.push((written, default.map(|default| self.copied(default))));
            } else {
                put!(text, "    {}\n", self.copied((index, after)));
            }
            index = after;
        }
        // Those with a default come last, as in the class the server runs.
        parameters.sort_by_key(|(_, default)| default.is_some());
        let (mut takes, mut sets, mut gives) = (String::new(), String::new(), Vec::new());
        for (declaration, default) in &parameters {
            let default = default.as_ref().map_or_else(String::new, |default| format!(" = {default}"));
            let (_, parameter) = declaration.split_once(char::is_whitespace).unwrap_or_default();
            let parameter = parameter.rsplit_once('{').map_or(parameter, |(parameter, _)| parameter).trim();
            let name = parameter.rsplit(char::is_whitespace).next().unwrap_or_default();
            put!(takes, ", {parameter}{default}");
            let member = name.trim_start_matches('@');
            put!(sets, "            pageStanding.{member} = {name};\n");
            gives.push(format!("{member}: {name}"));
        }
        if !parameters.is_empty() {
            put!(text, "\n    public {class_name}(\n");
            for (declaration, default) in parameters {
                let default = default.map_or_else(String::new, |default| format!(" = {default}"));
                put!(text, "        {declaration}{default},\n");
            }
            *text += "    ) {}\n";
        }
        put!(
            text,
            "\n    public static void pageShow(Component? pageShown{takes})\n    {{\n        if (pageShown is {class_name} pageStanding) {{\n{sets}            pageStanding.pageDraw();\n        }} else {{\n            const pageMade = new {class_name}({});\n            Dom.hold(pageMade);\n            pageMade.pageDraw();\n        }}\n    }}\n",
            gives.join(", "),
        );
    }

    /// The template of the nodes.
    fn block(&mut self, nodes: &[Node], drawing: bool) -> Block {
        let mut block = Block {
            html: String::new(),
            shape: Vec::new(),
            nodes: 0,
            places: Vec::new(),
            first: String::new(),
            last: 0,
            code: String::new(),
            drawing,
        };
        let items = self.items(nodes);
        // The view's own first and last node are where it stands in the page.
        let (shape, first, last) = self.siblings(&mut block, &items, None, drawing);
        block.shape = shape;
        block.first = first.unwrap_or_else(|| "0".to_owned());
        block.last = last.unwrap_or_else(|| {
            block.html += "<!>";
            block.shape.push(Shape::End);

            block.number()
        });

        block
    }

    /// The nodes as the page has them: text beside text is one node, whatever part of it is a value.
    fn items<'nodes>(&self, nodes: &'nodes [Node]) -> Vec<Item<'nodes>> {
        let mut items: Vec<Item<'nodes>> = Vec::new();
        for node in nodes {
            match node {
                Node::Text(_, text) => match items.last_mut() {
                    Some(Item::Values(parts)) => parts.push(Part::Text(text)),
                    _ => items.push(Item::Text(text)),
                },
                Node::Expression(range) if self.printed(*range) != Printed::Html => match items.last_mut() {
                    Some(Item::Values(parts)) => parts.push(Part::Value(*range)),
                    Some(Item::Text(text)) => {
                        let text: &'nodes [u8] = text;
                        items.pop();
                        items.push(Item::Values(vec![Part::Text(text), Part::Value(*range)]));
                    }
                    _ => items.push(Item::Values(vec![Part::Value(*range)])),
                },
                Node::Element(element) if !is_component(element) => items.push(Item::Element(element)),
                Node::Expression(_)
                | Node::If { .. }
                | Node::For { .. }
                | Node::Match { .. }
                | Node::Await(_)
                | Node::Element(_) => {
                    items.push(Item::Region(node));
                }
                Node::Hidden(_) | Node::Code(_) | Node::Import(_) | Node::RenderMode(_) | Node::Problem { .. } => {}
            }
        }

        items
    }

    /// Writes siblings in the element of the number, or in the one the block is in. Gives their structure, what the
    /// first is as the first line names it, and the number of the last where it has one.
    fn siblings(
        &mut self,
        block: &mut Block,
        items: &[Item<'_>],
        element: Option<usize>,
        drawing: bool,
    ) -> (Vec<Shape>, Option<String>, Option<usize>) {
        let outer = element.is_none();
        let (mut shape, mut first, mut last) = (Vec::with_capacity(items.len()), None, None);
        for (place, item) in items.iter().enumerate() {
            let before = place.checked_sub(1).and_then(|before| items.get(before));
            let after = items.get(place + 1);
            let numbered = matches!(before, Some(Item::Region(_))) || outer && (place == 0 || place + 1 == items.len());
            let next = block.nodes;
            if outer && place == 0 {
                first = Some(match item {
                    Item::Region(_) => format!("@{}", block.places.len()),
                    _ => next.to_string(),
                });
            }
            last = (!matches!(item, Item::Region(_))).then_some(next);
            match item {
                Item::Text(text) => {
                    if numbered {
                        block.number();
                    }
                    block.html += &String::from_utf8_lossy(text);
                    shape.push(Shape::Text { units: units(&decoded(text)), numbered });
                }
                Item::Values(parts) => {
                    let node = block.number();
                    let slot = block.place(node.to_string());
                    block.html.push(' ');
                    self.values(block, slot, parts);
                    shape.push(Shape::Value);
                }
                Item::Element(held) => shape.push(self.element(block, held, numbered, drawing)),
                Item::Region(node) => {
                    let within = element.map_or_else(|| "^".to_owned(), |element| element.to_string());
                    let before = match after {
                        Some(Item::Region(_)) => format!("@{}", block.places.len() + 1),
                        // The next node, or the one a template ends with, gets the next number.
                        Some(_) => block.nodes.to_string(),
                        None if outer => block.nodes.to_string(),
                        None if items.len() == 1 => String::new(),
                        None => ".".to_owned(),
                    };
                    let slot = block.place(format!("{within}<{before}"));
                    block.html += "<!>";
                    self.region(block, slot, node, drawing);
                    shape.push(Shape::Region);
                }
            }
        }

        (shape, first, last)
    }

    /// Gives the text of the slot, whose parts are text and values.
    fn values(&self, block: &mut Block, slot: usize, parts: &[Part<'_>]) {
        let value = if let [Part::Value(range)] = parts {
            let value = self.copied(*range);
            match self.printed(*range) {
                Printed::Int => {
                    put!(block.code, "        Dom.number({slot}, {value});\n");

                    return;
                }
                Printed::String => value,
                _ => format!("`${{{value}}}`"),
            }
        } else {
            let mut text = String::from("`");
            for part in parts {
                match part {
                    Part::Text(part) => {
                        text += &escape(decoded(part).as_bytes()).replace('`', "\\`").replace("\\\"", "\"")
                    }
                    Part::Value(range) => put!(text, "${{{}}}", self.copied(*range)),
                }
            }

            text.push('`');

            text
        };
        put!(block.code, "        Dom.text({slot}, {value});\n");
    }

    fn element(&mut self, block: &mut Block, element: &Element, numbered: bool, drawing: bool) -> Shape {
        let name = element.name.as_str();
        if name == "form" {
            self.check_form(element);
        }
        let drawing = drawing || name == "svg";
        let items = self.items(&element.children);
        let has_region = items.iter().any(|item| matches!(item, Item::Region(_)));
        let has_value = element.attributes.iter().any(|attribute| match self.copied(attribute.name).as_str() {
            "@attributes" => true,
            name => matches!(attribute.value, Value::Expression(_)) && name != "@key",
        });
        let node = (numbered || has_region || has_value).then(|| block.number());

        put!(block.html, "<{name}");
        let mut marked = false;
        for attribute in self.bound_last(element.attributes.iter().collect()) {
            marked |= self.attribute(block, name, attribute, node.unwrap_or(0));
        }
        block.html.push('>');
        let mut children = Vec::new();
        if !elements::element(name.as_bytes()).is_some_and(|known| known.void) {
            (children, ..) = self.siblings(block, &items, Some(node.unwrap_or(0)), drawing && name != "foreignObject");
            put!(block.html, "</{name}>");
        }

        Shape::Element { numbered: node.is_some(), marked, children }
    }

    /// Checks that the form has an input for each field its function needs, and none for a field there isn't.
    fn check_form(&mut self, element: &Element) {
        let form = element.attributes.iter().find_map(|attribute| match attribute.value {
            Value::Expression(range) if self.copied(attribute.name) == "@onsubmit" => {
                self.facts.forms.get(&self.start(range))
            }
            _ => None,
        });
        let Some(Form { name, fields }) = form else {
            return;
        };
        let mut inputs = Inputs::default();
        self.inputs(&element.children, &mut inputs);
        let listed: Vec<String> = fields.iter().map(|(field, _)| format!("`{field}`")).collect();
        for ((start, end), input) in &inputs.named {
            if !fields.iter().any(|(field, _)| field == input) {
                let message = format!("`{name}` has no field `{input}`. Its fields are {}.", listed.join(", "));
                self.problems.push((*start..*end, message));
            }
        }
        if inputs.more {
            return;
        }
        for (field, needed) in fields {
            if *needed && !inputs.named.iter().any(|(_, input)| input == field) {
                let message = format!(
                    "The form has no input for `{field}`, which `{name}` needs: write one, as `<input name=\"{field}\">`."
                );
                self.problems.push((element.at..element.at + "<form".len(), message));
            }
        }
    }

    /// Gathers the names of the inputs among the nodes.
    fn inputs(&self, nodes: &[Node], inputs: &mut Inputs) {
        for node in nodes {
            match node {
                Node::Element(element) => {
                    let name = element
                        .attributes
                        .iter()
                        .find(|attribute| self.source[attribute.name.0..attribute.name.1] == *b"name");
                    match name.map(|name| &name.value) {
                        Some(Value::Literal((start, end))) => {
                            let name = self.copied((*start, *end));
                            let name = name.split(['.', '[']).next().unwrap_or_default().to_owned();
                            inputs.named.push(((*start, *end), name));
                        }
                        Some(Value::Expression(_)) => inputs.more = true,
                        _ => inputs.more |= self.components.names_fields(&element.name),
                    }
                    self.inputs(&element.children, inputs);
                    for (_, nodes) in &element.slots {
                        self.inputs(nodes, inputs);
                    }
                }
                Node::If { branches, otherwise, .. } => {
                    for (_, nodes) in branches {
                        self.inputs(nodes, inputs);
                    }
                    self.inputs(otherwise.as_deref().unwrap_or_default(), inputs);
                }
                Node::For { body, .. } => self.inputs(body, inputs),
                Node::Match { arms, .. } => {
                    for (_, nodes) in arms {
                        self.inputs(nodes, inputs);
                    }
                }
                Node::Await(waited) => self.inputs(&waited.body, inputs),
                Node::Expression(range) => inputs.more |= self.printed(*range) == Printed::Html,
                _ => {}
            }
        }
    }

    /// Writes an attribute of the element of the number, and gives whether it is an event.
    fn attribute(&mut self, block: &mut Block, element: &str, attribute: &Attr, node: usize) -> bool {
        let name = self.copied(attribute.name);
        if name == "@attributes" {
            let slot = block.place(format!("{node}&"));
            put!(block.code, "        Dom.attributes({slot}, this.attributes);\n");

            return true;
        }
        let range = match attribute.value {
            Value::None => {
                put!(block.html, " {name}");

                return false;
            }
            Value::Literal(range) => {
                put!(block.html, " {name}=\"{}\"", self.copied(range).replace('"', "&quot;"));

                return false;
            }
            Value::Expression(range) => range,
        };
        let value = self.copied(range);
        if name == "@key" {
            return false;
        }
        if name == "@bind" {
            self.bound(block, element, range, node);

            return true;
        }
        if name == "@props" {
            let slot = block.place(format!("{node}:props"));
            put!(block.code, "        Dom.property({slot}, {value});\n");

            return false;
        }
        if name == "@attach" {
            let slot = block.place(format!("{node}*"));
            let gives = self.facts.handlers.get(&self.start(range)).is_some_and(|handler| handler.gives);
            let run = format!("({value})(Dom.element())");
            let run = if gives { format!("Dom.leaves({run})") } else { run };
            put!(block.code, "        if (Dom.attaches({slot})) {{ Dom.attach({slot}, () => {{ {run}; }}); }}\n");

            return false;
        }
        if let Some(event) = name.strip_prefix("@on") {
            let slot = block.place(format!("{node}!{event}"));
            let handler = self.handler(event, range);
            put!(block.code, "        if (Dom.wants({slot})) {{ Dom.on({slot}, {handler}); }}\n");

            return true;
        }
        let kind = attribute_kind(element, &name).unwrap_or(Attribute::Text);
        if name == "class" {
            // Most are empty at first, and a copy of the template has the empty one already.
            block.html += " class=\"\"";
        }
        let target = Target::Slot(block.place(format!("{node}:{name}")));
        let set = self.set(&target, element, &name, kind, range);
        block.code += &set;

        false
    }

    /// The statement that gives the attribute its value.
    fn set(&mut self, target: &Target, element: &str, name: &str, kind: Attribute, range: Range) -> String {
        // What a visitor changes in a field is its property. The attribute is what it starts with.
        let property = matches!(
            (element, name),
            ("input" | "textarea" | "select" | "", "value")
                | ("input" | "", "checked")
                | ("option", "selected")
                | ("audio" | "video", "muted")
        );
        let printed = self.printed(range);
        let text = |value: &str| match printed {
            Printed::String => value.to_owned(),
            _ => format!("`${{{value}}}`"),
        };
        let call = |value: &str| match (kind, property) {
            (Attribute::Flag, true) => target.call("toggle", value),
            (Attribute::Flag, false) => target.call("flag", value),
            (Attribute::Url, _) => target.call("attribute", &format!("({value}).value")),
            (Attribute::Text, true) => target.call("property", &text(value)),
            (Attribute::Text, false) => target.call("attribute", &text(value)),
        };
        let value = self.copied(range);
        if !self.facts.nullable.contains(&self.start(range)) {
            return format!("        {};\n", call(&value));
        }
        let held = self.name("held");

        format!(
            "        const {held} = {value};\n        if ({held} is null) {{\n            {};\n        }} else {{\n            {};\n        }}\n",
            target.none(),
            call(&held),
        )
    }

    /// The attributes with a `@bind` after the value its field stands for.
    fn bound_last<'attr>(&self, mut attributes: Vec<&'attr Attr>) -> Vec<&'attr Attr> {
        attributes.sort_by_key(|attribute| self.copied(attribute.name) == "@bind");

        attributes
    }

    /// The name of the property of a field that is tied to a value of the class, what shows the value, and what takes
    /// what the visitor typed.
    fn tied(&mut self, range: Range) -> (&'static str, &'static str, String, String) {
        let value = self.copied(range);
        match self.printed(range) {
            Printed::Bool => ("checked", "toggle", value.clone(), format!("{value} = Dom.checked();")),
            Printed::Int => (
                "bound",
                "property",
                format!("`${{{value}}}`"),
                format!("if (Dom.typedInt() is int typed) {{ {value} = typed; }}"),
            ),
            Printed::Enum => {
                ("bound", "property", format!("`${{({value}).value}}`"), format!("{value} = Dom.picked({value});"))
            }
            Printed::String => ("bound", "property", value.clone(), format!("{value} = Dom.typed();")),
            Printed::Html | Printed::Other => {
                let message =
                    "`@bind` ties a field to a `string`, an `int`, a `bool` or an enum whose cases have values.";
                self.problems.push((range.0..range.1, message.to_owned()));

                ("bound", "property", value, String::new())
            }
        }
    }

    /// Ties what a field of the page holds to a field of the class.
    fn bound(&mut self, block: &mut Block, element: &str, range: Range, node: usize) {
        let event = if element == "select" { "change" } else { "input" };
        let (property, show, value, read) = self.tied(range);
        // A `<select>` holds no value before its options do, so its own is written once they stand.
        let show = Target::Slot(block.place(format!("{node}:{property}"))).call(show, &value);
        let slot = block.place(format!("{node}!{event}"));
        put!(block.code, "        {show};\n");
        put!(block.code, "        if (Dom.wants({slot})) {{ Dom.on({slot}, () => {{ {read} }}); }}\n");
    }

    /// The statements that hand the attributes on to the element a component names.
    fn handed(&mut self, attributes: &[&Attr]) -> String {
        let mut code = String::new();
        for attribute in self.bound_last(attributes.to_vec()) {
            let name = self.copied(attribute.name);
            let kind = elements::attribute_kind_of_any(&name);
            let target = Target::Handed(name.clone());
            match attribute.value {
                Value::None if name == "@attributes" => {
                    code += "        Dom.handAll(this.attributes);\n";
                }
                Value::None if kind == Attribute::Flag => put!(code, "        {};\n", target.call("flag", "true")),
                Value::None => put!(code, "        {};\n", target.call("attribute", "\"\"")),
                Value::Literal((start, end)) => {
                    let text = format!("\"{}\"", escape(decoded(&self.source[start..end]).as_bytes()));
                    put!(code, "        {};\n", target.call("attribute", &text));
                }
                Value::Expression(range) if name == "@bind" => {
                    let (property, show, value, read) = self.tied(range);
                    let show = Target::Handed(property.to_owned()).call(show, &value);
                    put!(
                        code,
                        "        {show};\n        if (Dom.handWants(\"input\")) {{ Dom.handOn(() => {{ {read} }}); }}\n"
                    );
                }
                Value::Expression(range) => {
                    if let Some(event) = name.strip_prefix("@on") {
                        let handler = self.handler(event, range);
                        put!(code, "        if (Dom.handWants(\"{event}\")) {{ Dom.handOn({handler}); }}\n");
                    } else {
                        code += &self.set(&target, "", &name, kind, range);
                    }
                }
            }
        }

        code
    }

    /// The function without parameters the event calls.
    fn handler(&self, event: &str, range: Range) -> String {
        let value = self.copied(range);
        let Some(Handler { takes, waits, .. }) = self.facts.handlers.get(&self.start(range)) else {
            return value;
        };
        // A form's function takes what the visitor wrote in the form, once it is what the type holds.
        if let (Some(form), "submit") = (takes, event)
            && !form.starts_with("Sharp.Browser.")
        {
            let send = if *waits { "start" } else { "send" };

            return format!("() => Forms.{send}({value})");
        }
        let event = takes
            .as_ref()
            .map_or_else(String::new, |class| format!("Dom.current{}()", class.rsplit('.').next().unwrap_or(class)));
        match (takes, waits) {
            (None, false) => value,
            (Some(_), false) => format!("() => ({value})({event})"),
            (_, true) => format!("() => Dom.start(({value})({event}))"),
        }
    }

    /// Writes what the region of the slot shows.
    fn region(&mut self, block: &mut Block, slot: usize, node: &Node, drawing: bool) {
        match node {
            Node::Expression(range) => {
                put!(block.code, "        Dom.html({slot}, {});\n", self.copied(*range));
            }
            Node::If { branches, otherwise, .. } => {
                for (index, (condition, body)) in branches.iter().enumerate() {
                    let word = if index == 0 { "        if" } else { " else if" };
                    let shown = self.shown(slot, body, drawing);
                    put!(block.code, "{word} ({}) {{\n{shown}        }}", self.copied(*condition));
                }
                let shown = self.shown(slot, otherwise.as_deref().unwrap_or_default(), drawing);
                put!(block.code, " else {{\n{shown}        }}\n");
            }
            Node::Match { subject, arms, .. } => {
                put!(block.code, "        match ({}) {{\n", self.copied(*subject));
                for (pattern, body) in arms {
                    let shown = self.shown(slot, body, drawing);
                    put!(block.code, "            {} => {{\n{shown}            }},\n", self.copied(*pattern));
                }
                block.code += "        }\n";
            }
            Node::For { header, body, .. } => {
                let row = self.block(body, drawing);
                let open = match self.key(body) {
                    Some(range) if self.printed(range) == Printed::Int => {
                        format!("row({}, {})", row.template(), self.copied(range))
                    }
                    Some(range) if self.printed(range) == Printed::String => {
                        format!("rowOf({}, {})", row.template(), self.copied(range))
                    }
                    Some(range) => format!("rowOf({}, `${{{}}}`)", row.template(), self.copied(range)),
                    None => format!("nextRow({})", row.template()),
                };
                put!(
                    block.code,
                    "        Dom.rows({slot});\n        for ({}) {{\n        Dom.{open};\n{}        Dom.close();\n        }}\n        Dom.endRows();\n",
                    self.copied(*header),
                    row.code,
                );
            }
            Node::Await(waited) => self.awaited(block, slot, waited, drawing),
            Node::Element(element) => self.component(block, slot, element, drawing),
            _ => {}
        }
    }

    /// Shows the block once the value is there. The page asks for the value again when what the call takes is another.
    fn awaited(&mut self, block: &mut Block, slot: usize, waited: &Await, drawing: bool) {
        let load = self.name("load");
        let value = self.copied(waited.value);
        put!(block.code, "        const {load} = Loads.at({slot}, {}, {value});\n", self.asked(waited.value));
        let mut shown = String::new();
        if let Some((name, writes)) = waited.name {
            let (word, name) = (if writes { "let" } else { "const" }, self.copied(name));
            put!(shown, "        {word} {name} = {load}.value;\n");
            if writes {
                put!(shown, "        {load}.keep(Dom.keep(() => {{ {load}.put({name}); }}));\n");
            }
        }
        shown += &self.shown(slot, &waited.body, drawing);
        put!(block.code, "        if ({load}.done) {{\n{shown}        }}");
        if let Some(catch) = &waited.catch {
            let shown = self.shown(slot, catch, drawing);
            put!(block.code, " else if ({load}.failed) {{\n{shown}        }}");
        }
        let shown = self.shown(slot, waited.loading.as_deref().unwrap_or_default(), drawing);
        put!(block.code, " else {{\n{shown}        }}\n");
    }

    /// What the call of the expression takes, as text that is the same for the same values.
    fn asked(&self, range: Range) -> String {
        let value = self.copied(range);
        let mut parts = Vec::new();
        if let Some(inside) = last_call(value.trim_end()) {
            let mut start = 0;
            for (at, _) in top_level_commas(inside).chain([(inside.len(), ',')]) {
                let part = inside[start..at].trim();
                start = at + 1;
                if !part.is_empty() {
                    parts.push(format!("${{Json.encode({})}}", unnamed(part)));
                }
            }
        }

        if parts.is_empty() { "\"\"".to_owned() } else { format!("`{}`", parts.join(",")) }
    }

    /// The statements that show the nodes in the region, or nothing where there are none.
    fn shown(&mut self, slot: usize, nodes: &[Node], drawing: bool) -> String {
        if self.items(nodes).is_empty() {
            return format!("        Dom.none({slot});\n");
        }
        let block = self.block(nodes, drawing);

        format!("        Dom.openIn({slot}, {});\n{}        Dom.close();\n", block.template(), block.code)
    }

    /// The expression of the `@key` of a row.
    fn key(&self, body: &[Node]) -> Option<Range> {
        body.iter().find_map(|node| {
            let Node::Element(element) = node else {
                return None;
            };
            element.attributes.iter().find_map(|attribute| match attribute.value {
                Value::Expression(range) if self.copied(attribute.name) == "@key" => Some(range),
                _ => None,
            })
        })
    }

    /// Draws a component in the region.
    fn component(&mut self, block: &mut Block, slot: usize, element: &Element, drawing: bool) {
        let mut values = Vec::new();
        let (handed, taken): (Vec<&Attr>, Vec<&Attr>) = element.attributes.iter().partition(|attribute| {
            let name = self.copied(attribute.name);

            name != "@key" && self.components.hands_on(&element.name, &name)
        });
        if !handed.is_empty() {
            let code = self.handed(&handed);
            let given = self.name("given");
            put!(block.code, "        const {given} = Html.drawn(Dom.keep(() => {{\n{code}        }}));\n");
            values.push(("attributes".to_owned(), given));
        }
        for attribute in taken {
            let name = self.copied(attribute.name);
            if name.starts_with('@') {
                continue;
            }
            let value = match attribute.value {
                Value::None => "true".to_owned(),
                Value::Literal(range @ (start, end)) => self
                    .components
                    .literal(&element.name, &name, &self.copied(range))
                    .unwrap_or_else(|| format!("\"{}\"", escape(&self.source[start..end]))),
                Value::Expression(range) => self.copied(range),
            };
            values.push((name, value));
        }
        let content = ("content", &element.children);
        for (parameter, nodes) in element.slots.iter().map(|(name, nodes)| (name.as_str(), nodes)).chain([content]) {
            let is_empty = self.items(nodes).is_empty();
            if is_empty
                && !(parameter == "content" && !element.is_single && self.components.needs_content(&element.name))
            {
                continue;
            }
            let content = self.block(nodes, drawing);
            let template = content.template();
            let drawn = format!("        Dom.open({template});\n{}        Dom.close();\n", content.code);
            let content = self.name("content");
            put!(block.code, "        const {content} = Html.drawn(Dom.keep(() => {{\n{drawn}        }}));\n");
            values.push((parameter.to_owned(), content));
        }
        put!(block.code, "        {}.pageShow(Dom.component({slot})", element.name);
        for (parameter, value) in values {
            put!(block.code, ", {parameter}: {value}");
        }
        block.code += ");\n";
    }
}

/// What stands between the parentheses the expression ends with.
fn last_call(value: &str) -> Option<&str> {
    let held = value.strip_suffix(')')?;
    let mut depth = 0usize;
    let mut open = None;
    for (at, character) in outside_strings(held) {
        match character {
            '(' | '[' | '{' => {
                if depth == 0 {
                    open = Some(at);
                }
                depth += 1;
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }

    (depth == 1).then_some(&held[open? + 1..])
}

fn top_level_commas(text: &str) -> impl Iterator<Item = (usize, char)> {
    let mut depth = 0usize;

    outside_strings(text).filter(move |(_, character)| {
        match character {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }

        *character == ',' && depth == 0
    })
}

/// The characters of the code that are in no string.
fn outside_strings(text: &str) -> impl Iterator<Item = (usize, char)> {
    let (mut quote, mut escaped) = (None, false);

    text.char_indices().filter(move |(_, character)| {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if *character == '\\' {
                escaped = true;
            } else if *character == open {
                quote = None;
            }

            return false;
        }
        if matches!(character, '"' | '\'' | '`') {
            quote = Some(*character);
        }

        quote.is_none()
    })
}

/// The argument without the name it is passed by.
fn unnamed(argument: &str) -> &str {
    let name = argument.chars().take_while(|character| character.is_ascii_alphanumeric() || *character == '_').count();
    let rest = &argument[name..];

    if name > 0 && rest.starts_with(':') { rest[1..].trim_start() } else { argument }
}

fn is_component(element: &Element) -> bool {
    element.name.starts_with(|first: char| first.is_ascii_uppercase())
}

/// How many units of UTF-16 the text has.
fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The text of a page that HTML writes as `text`, with each entity as its character.
pub(super) fn decoded(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let mut held = String::with_capacity(text.len());
    let mut rest = text.as_ref();
    while let Some(at) = rest.find('&') {
        held += &rest[..at];
        rest = &rest[at..];
        let named = rest.find(';').and_then(|end| Some((character(&rest[1..end])?, end + 1)));
        let (character, length) = named.unwrap_or(('&', 1));
        held.push(character);
        rest = &rest[length..];
    }

    held.push_str(rest);

    held
}

/// The character of an entity.
fn character(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let number = match number.strip_prefix(['x', 'X']) {
            Some(number) => u32::from_str_radix(number, 16),
            None => number.parse(),
        };

        return char::from_u32(number.ok()?);
    }

    ENTITIES.iter().find(|(known, _)| *known == name).map(|(_, character)| *character)
}

/// The entities pages write. A view writes any other character as itself.
const ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("hellip", '…'),
    ("mdash", '\u{2014}'),
    ("ndash", '\u{2013}'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("bull", '•'),
    ("middot", '·'),
    ("times", '×'),
    ("divide", '÷'),
    ("minus", '−'),
    ("plusmn", '±'),
    ("deg", '°'),
    ("para", '¶'),
    ("sect", '§'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("larr", '←'),
    ("uarr", '↑'),
    ("rarr", '→'),
    ("darr", '↓'),
    ("check", '✓'),
    ("star", '☆'),
    ("starf", '★'),
    ("shy", '\u{ad}'),
    ("zwj", '\u{200d}'),
    ("zwnj", '\u{200c}'),
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
];
