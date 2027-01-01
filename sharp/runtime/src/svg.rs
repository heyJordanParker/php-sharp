//! `Svg.sanitize`: untrusted SVG, read strictly as XML and written again by an allowlist, as DOMPurify and ammonia do.
//!
//! What no list here names is never written, so a name nobody thought of is as safe as one somebody did.

use std::mem::ManuallyDrop;

use foldhash::HashMap;
use foldhash::HashMapExt;
use foldhash::HashSet;
use foldhash::HashSetExt;
use roxmltree::Document;
use roxmltree::Node;
use roxmltree::ParsingOptions;

use crate::url;
use crate::value::List;
use crate::value::Text;

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// DOMPurify's SVG elements that a browser still knows, and `use`, whose reference [`Uses`] and [`refers_safely`] keep
/// in its own document. `animate` and `set` are none of them, since each can write a `javascript:` URL into an `href`.
const ELEMENTS: [&str; 57] = [
    "a",
    "animateMotion",
    "animateTransform",
    "circle",
    "clipPath",
    "defs",
    "desc",
    "ellipse",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "filter",
    "g",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "mpath",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "stop",
    "style",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "tspan",
    "use",
    "view",
];

/// The elements that hold text alone. A browser reads what stands in a `title` or a `desc` as HTML once the SVG stands
/// in a page.
const TEXT_ELEMENTS: [&str; 3] = ["desc", "style", "title"];

/// The attributes a browser reads as CSS, which may name a part of the same document, as `fill="url(#sky)"` does.
const CSS_ATTRIBUTES: [&str; 61] = [
    "alignment-baseline",
    "baseline-shift",
    "clip",
    "clip-path",
    "clip-rule",
    "color",
    "color-interpolation",
    "color-interpolation-filters",
    "color-rendering",
    "direction",
    "display",
    "dominant-baseline",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flood-color",
    "flood-opacity",
    "font-family",
    "font-size",
    "font-size-adjust",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-weight",
    "gradientTransform",
    "image-rendering",
    "letter-spacing",
    "lighting-color",
    "marker-end",
    "marker-mid",
    "marker-start",
    "mask",
    "mask-type",
    "opacity",
    "overflow",
    "paint-order",
    "patternTransform",
    "pointer-events",
    "shape-rendering",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "text-anchor",
    "text-decoration",
    "text-orientation",
    "text-rendering",
    "transform",
    "transform-origin",
    "unicode-bidi",
    "vector-effect",
    "visibility",
    "word-spacing",
    "writing-mode",
];

/// The attributes whose value names nothing a browser loads or runs, each written as it stands.
const PLAIN_ATTRIBUTES: [&str; 121] = [
    "accumulate",
    "additive",
    "amplitude",
    "attributeType",
    "azimuth",
    "baseFrequency",
    "begin",
    "bias",
    "by",
    "calcMode",
    "class",
    "clipPathUnits",
    "cx",
    "cy",
    "d",
    "diffuseConstant",
    "divisor",
    "dur",
    "dx",
    "dy",
    "edgeMode",
    "elevation",
    "end",
    "exponent",
    "filterUnits",
    "fr",
    "from",
    "fx",
    "fy",
    "gradientUnits",
    "height",
    "id",
    "in",
    "in2",
    "intercept",
    "k1",
    "k2",
    "k3",
    "k4",
    "kernelMatrix",
    "kernelUnitLength",
    "keyPoints",
    "keySplines",
    "keyTimes",
    "lang",
    "lengthAdjust",
    "limitingConeAngle",
    "markerHeight",
    "markerUnits",
    "markerWidth",
    "maskContentUnits",
    "maskUnits",
    "max",
    "media",
    "method",
    "min",
    "mode",
    "numOctaves",
    "offset",
    "operator",
    "order",
    "orient",
    "origin",
    "path",
    "pathLength",
    "patternContentUnits",
    "patternUnits",
    "points",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "r",
    "radius",
    "refX",
    "refY",
    "repeatCount",
    "repeatDur",
    "requiredExtensions",
    "restart",
    "result",
    "role",
    "rotate",
    "rx",
    "ry",
    "scale",
    "seed",
    "side",
    "slope",
    "spacing",
    "specularConstant",
    "specularExponent",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stitchTiles",
    "surfaceScale",
    "systemLanguage",
    "tabindex",
    "tableValues",
    "targetX",
    "targetY",
    "textLength",
    "to",
    "type",
    "values",
    "version",
    "viewBox",
    "width",
    "x",
    "x1",
    "x2",
    "xChannelSelector",
    "y",
    "y1",
    "y2",
    "yChannelSelector",
    "z",
    "zoomAndPan",
];

/// What an animation may change, so none of them reaches an `href`.
const ANIMATED_ATTRIBUTES: [&str; 3] = ["gradientTransform", "patternTransform", "transform"];

/// The functions CSS may call, and the tests of a selector or a media query that are written as one. None loads a file
/// or runs code, which `url`, `image-set`, `src` and `expression` do.
const CSS_FUNCTIONS: [&str; 62] = [
    "blur",
    "brightness",
    "calc",
    "circle",
    "clamp",
    "color",
    "color-mix",
    "contrast",
    "cubic-bezier",
    "dir",
    "drop-shadow",
    "ellipse",
    "grayscale",
    "has",
    "hsl",
    "hsla",
    "hue-rotate",
    "hwb",
    "inset",
    "invert",
    "is",
    "lab",
    "lang",
    "lch",
    "matrix",
    "matrix3d",
    "max",
    "media",
    "min",
    "not",
    "nth-child",
    "nth-last-child",
    "nth-last-of-type",
    "nth-of-type",
    "oklab",
    "oklch",
    "opacity",
    "path",
    "perspective",
    "polygon",
    "rgb",
    "rgba",
    "rotate",
    "rotate3d",
    "rotatex",
    "rotatey",
    "rotatez",
    "saturate",
    "scale",
    "scale3d",
    "scalex",
    "scaley",
    "sepia",
    "skew",
    "skewx",
    "skewy",
    "steps",
    "translate",
    "translate3d",
    "translatex",
    "translatey",
    "var",
];

/// The rules of a style sheet that start with `@` and load nothing, as `@import` does.
const CSS_RULES: [&str; 3] = ["-webkit-keyframes", "keyframes", "media"];

/// The schemes a link or an image may have.
const SCHEMES: [&str; 4] = ["http", "https", "mailto", "tel"];

/// The images an address may hold itself. An SVG is none of them, since nobody sanitized it.
const DATA_IMAGES: [&str; 8] = ["avif", "bmp", "gif", "jpeg", "jpg", "pjpeg", "png", "webp"];

/// How many elements one `use` may draw through others, and how deep they may nest: svg-sanitize's two limits. Ten
/// levels of ten `use`s each fit in 1 KB, and a browser would draw ten billion shapes for them.
const MOST_USES: usize = 1000;
const DEEPEST_USE: usize = 15;

/// How many attributes an element may have, and how many prefixes a document may name. The parser compares each
/// attribute of an element with the others, and copies the prefixes an element has to each one below that names
/// another, so 640 KB of attributes held a processor for 17 s, and 230 KB of prefixes took 80 MB. A drawing has a few
/// dozen attributes an element, and ten prefixes.
const MOST_ATTRIBUTES: usize = 1000;
const MOST_PREFIXES: usize = 100;

/// Why an input gives no SVG.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is no well-formed XML in UTF-8, or has more attributes or prefixes than any drawing, and why.
    Xml(String),
    /// It declares a DTD, whose entities could read files and grow without end.
    Dtd,
    /// Its root is no `svg`, and the root's name.
    Root(String),
}

/// What a caller takes out beside what is never written.
#[derive(Debug, Default)]
pub struct Options<'name> {
    pub forbidden_elements: Vec<&'name [u8]>,
    pub forbidden_attributes: Vec<&'name [u8]>,
    /// Whether no link and no image may name another host.
    pub local: bool,
}

/// `Internal.svgSanitize`: how it went, `sanitized`, `xml`, `dtd` or `root`, and then the SVG, the problem or the name
/// of the root.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_svg_sanitize(
    input: ManuallyDrop<Text>,
    elements: ManuallyDrop<List<Text>>,
    attributes: ManuallyDrop<List<Text>>,
    remote: bool,
) -> List<Text> {
    let options = Options {
        forbidden_elements: elements.iter().map(|name| &**name).collect(),
        forbidden_attributes: attributes.iter().map(|name| &**name).collect(),
        local: !remote,
    };
    let (outcome, text) = match sanitize(&input, &options) {
        Ok(svg) => ("sanitized", svg),
        Err(Refusal::Xml(problem)) => ("xml", problem),
        Err(Refusal::Dtd) => ("dtd", String::new()),
        Err(Refusal::Root(name)) => ("root", name),
    };

    List::new(vec![Text::of(outcome.as_bytes()), Text::new(text.into_bytes())])
}

/// The SVG of `input` with only what the lists name, less what `options` forbids.
///
/// # Errors
///
/// Returns why `input` is no SVG document this reads.
pub fn sanitize(input: &[u8], options: &Options<'_>) -> Result<String, Refusal> {
    let source = std::str::from_utf8(input)
        .map_err(|error| Refusal::Xml(format!("the byte at offset {} is no UTF-8", error.valid_up_to())))?;
    if let Some(excess) = excess(source) {
        return Err(Refusal::Xml(excess));
    }
    let document = Document::parse_with_options(source, ParsingOptions::default()).map_err(|error| match error {
        roxmltree::Error::DtdDetected => Refusal::Dtd,
        other => Refusal::Xml(other.to_string()),
    })?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace().is_some_and(|namespace| namespace != SVG) {
        return Err(Refusal::Root(root.tag_name().name().to_owned()));
    }

    Ok(written(root, options))
}

/// What `source` has more of than the parser should read, which its text shows before any of it is parsed: an attribute
/// is a `=` before a quote, and its value holds no `<`.
fn excess(source: &str) -> Option<String> {
    let crowded = source.split('<').any(|tag| {
        let signs = tag.match_indices('=').map(|(at, _)| tag[at + 1..].trim_ascii_start());

        signs.filter(|value| value.starts_with(['"', '\''])).nth(MOST_ATTRIBUTES).is_some()
    });
    if crowded {
        return Some(format!("an element has more than {MOST_ATTRIBUTES} attributes"));
    }
    let mut prefixes = HashSet::new();
    for after in source.split("xmlns:").skip(1) {
        prefixes.insert(after.split(|character: char| character == '=' || character.is_ascii_whitespace()).next());
        if prefixes.len() > MOST_PREFIXES {
            return Some(format!("the document names more than {MOST_PREFIXES} namespace prefixes"));
        }
    }

    None
}

fn written(root: Node<'_, '_>, options: &Options<'_>) -> String {
    let mut uses = Uses::of(root, options);
    let mut svg = String::new();
    let mut links = false;
    let mut open: Vec<Open<'_>> = Vec::new();
    for node in kept(root, options) {
        while let Some(element) = open.pop_if(|element| element.end <= node.range().start) {
            element.close(&mut svg);
        }
        if let Some(text) = node.text().filter(|_| node.is_text()) {
            if node.parent_element().is_none_or(|parent| parent.tag_name().name() != "style") {
                escape(&mut svg, text, false);
            }
            continue;
        }
        let name = node.tag_name().name();
        let sheet = (name == "style").then(|| {
            style_sheet(&node.children().filter(Node::is_text).filter_map(|text| text.text()).collect::<String>())
        });
        if sheet.as_ref().is_some_and(String::is_empty) {
            continue;
        }
        svg.push('<');
        svg.push_str(name);
        for attribute in node.attributes() {
            let prefix = match attribute.namespace() {
                None => "",
                Some(XLINK) => "xlink:",
                Some(XML) => "xml:",
                Some(_) => continue,
            };
            if forbidden(&options.forbidden_attributes, prefix, attribute.name()) {
                continue;
            }
            let Some(value) = allowed(name, prefix, attribute.name(), attribute.value(), options.local, &mut uses)
            else {
                continue;
            };
            links |= prefix == "xlink:";
            svg.push(' ');
            svg.push_str(prefix);
            svg.push_str(attribute.name());
            svg.push_str("=\"");
            escape(&mut svg, &value, true);
            svg.push('"');
        }
        svg.push('>');
        open.push(Open { name, end: node.range().end, written: svg.len() });
        if let Some(sheet) = sheet {
            escape(&mut svg, &sheet, false);
        }
    }
    while let Some(element) = open.pop() {
        element.close(&mut svg);
    }

    // The root names the namespaces of all below it, whatever prefixes the input gave them.
    let namespaces =
        if links { format!(" xmlns=\"{SVG}\" xmlns:xlink=\"{XLINK}\"") } else { format!(" xmlns=\"{SVG}\"") };
    svg.insert_str("<svg".len(), &namespaces);

    svg
}

/// An element whose start tag is written.
struct Open<'tree> {
    name: &'tree str,
    /// Where it ends in the input.
    end: usize,
    /// How long the SVG was once its start tag stood.
    written: usize,
}

impl Open<'_> {
    fn close(self, svg: &mut String) {
        if svg.len() == self.written {
            svg.truncate(self.written - 1);
            svg.push_str("/>");
        } else {
            svg.push_str("</");
            svg.push_str(self.name);
            svg.push('>');
        }
    }
}

/// The elements and the texts that are written, in the document's order. An element that is none of them goes with all
/// it holds, as a browser draws nothing of an element it doesn't know.
fn kept<'tree, 'input>(root: Node<'tree, 'input>, options: &Options<'_>) -> impl Iterator<Item = Node<'tree, 'input>> {
    let mut past = 0;
    root.descendants().filter(move |node| {
        if node.range().start < past {
            return false;
        }
        if node.is_element() && *node != root && !is_kept(*node, root, options) {
            past = node.range().end;
            return false;
        }

        node.is_element() || node.is_text()
    })
}

fn is_kept(node: Node<'_, '_>, root: Node<'_, '_>, options: &Options<'_>) -> bool {
    let name = node.tag_name().name();

    node.tag_name().namespace() == root.tag_name().namespace()
        && (ELEMENTS.contains(&name) || TEXT_ELEMENTS.contains(&name))
        && !forbidden(&options.forbidden_elements, "", name)
        && !node.parent_element().is_some_and(|parent| TEXT_ELEMENTS.contains(&parent.tag_name().name()))
}

/// Whether the caller forbids `name`, in any case, with its prefix or without one.
fn forbidden(names: &[&[u8]], prefix: &str, name: &str) -> bool {
    names.iter().any(|forbidden| {
        let (start, local) = forbidden.split_at(forbidden.len().saturating_sub(name.len()));

        local.eq_ignore_ascii_case(name.as_bytes())
            && (start.is_empty() || start.eq_ignore_ascii_case(prefix.as_bytes()))
    })
}

/// What is written of an attribute's value, or `None` when the attribute is left out.
fn allowed(element: &str, prefix: &str, name: &str, value: &str, local: bool, uses: &mut Uses<'_>) -> Option<String> {
    let safe = match (prefix, name) {
        ("" | "xlink:", "href") => {
            refers_safely(element, value, local) && (element != "use" || uses.fit(&target(value)))
        }
        ("xml:", "space" | "lang") => true,
        ("", "style") => return Some(declarations(value)).filter(|style| !style.is_empty()),
        ("", "attributeName") => ANIMATED_ATTRIBUTES.contains(&value),
        ("", _) => {
            PLAIN_ATTRIBUTES.contains(&name)
                || name.starts_with("aria-")
                || CSS_ATTRIBUTES.contains(&name) && is_harmless_css(value, true)
        }
        _ => false,
    };

    safe.then(|| value.to_owned())
}

/// Whether a browser that follows or loads `value` from `element` runs nothing. Only a link and an image may leave the
/// document, and only an image may hold its data.
fn refers_safely(element: &str, value: &str, local: bool) -> bool {
    let value = value.trim_matches(|character| character <= ' ');
    if value.starts_with('#') {
        return true;
    }
    let image = matches!(element, "image" | "feImage");
    if element != "a" && !image {
        return false;
    }
    // A browser takes a tab and a line break out of a URL before it reads its scheme.
    let address: String =
        value.chars().filter(|character| !character.is_whitespace() && !character.is_control()).collect();
    let end = address.find([':', '/', '\\', '?', '#']).unwrap_or(address.len());
    let (scheme, rest) = address.split_at(end);
    let Some(rest) = rest.strip_prefix(':') else {
        return !(local && address.starts_with(['/', '\\']) && address[1..].starts_with(['/', '\\']));
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme == "data" {
        let kind = rest.split([';', ',']).next().unwrap_or_default().to_ascii_lowercase();
        return image && kind.strip_prefix("image/").is_some_and(|kind| DATA_IMAGES.contains(&kind));
    }

    SCHEMES.contains(&scheme.as_str()) && !(local && scheme.starts_with("http"))
}

/// The id a reference to the same document names, as a browser reads it.
fn target(value: &str) -> String {
    let value = value.trim_matches(|character| character <= ' ');
    let id: String = value.chars().skip(1).filter(|character| !matches!(character, '\t' | '\n' | '\r')).collect();

    String::from_utf8_lossy(&url::rawurldecode(id.as_bytes())).into_owned()
}

/// How many elements each `use` draws through the `use`s below its target.
struct Uses<'tree> {
    /// Where the element of each id stands in the input.
    ids: HashMap<&'tree str, std::ops::Range<usize>>,
    /// Where each `use` stands, and the id it draws, in the document's order.
    references: Vec<(usize, String)>,
    /// How many elements an id draws, once it is counted.
    counted: HashMap<String, usize>,
}

impl<'tree> Uses<'tree> {
    fn of(root: Node<'tree, '_>, options: &Options<'_>) -> Self {
        let mut found = Self { ids: HashMap::new(), references: Vec::new(), counted: HashMap::new() };
        for node in kept(root, options).filter(Node::is_element) {
            if let Some(id) = node.attribute("id") {
                found.ids.entry(id).or_insert(node.range());
            }
            if node.tag_name().name() == "use" {
                let addresses = node.attributes().filter(|attribute| attribute.name() == "href");
                found.references.extend(addresses.map(|attribute| (node.range().start, target(attribute.value()))));
            }
        }

        found
    }

    /// Whether a `use` of `id` draws no more than a browser should.
    fn fit(&mut self, id: &str) -> bool {
        self.count(id, 0) <= MOST_USES
    }

    fn count(&mut self, id: &str, depth: usize) -> usize {
        if let Some(count) = self.counted.get(id) {
            return *count;
        }
        let Some(range) = self.ids.get(id) else {
            return 0;
        };
        if depth == DEEPEST_USE {
            return MOST_USES + 1;
        }
        let first = self.references.partition_point(|(at, _)| *at < range.start);
        let last = self.references.partition_point(|(at, _)| *at < range.end);
        let mut count = 0;
        for at in first..last {
            if count > MOST_USES {
                break;
            }
            let next = self.references[at].1.clone();
            count += 1 + self.count(&next, depth + 1);
        }
        self.counted.insert(id.to_owned(), count);

        count
    }
}

/// Whether CSS loads nothing and runs nothing, wherever in a style it stands: it calls only the functions of
/// [`CSS_FUNCTIONS`], and `url` for a part of the same document when it may. An escape could spell any other name.
fn is_harmless_css(css: &str, fragments: bool) -> bool {
    if css.contains(['\\', '@']) {
        return false;
    }
    let mut rest = css;
    while let Some((before, after)) = rest.split_once('(') {
        let named = |character: char| character.is_alphanumeric() || matches!(character, '-' | '_');
        let name = before[before.trim_end_matches(named).len()..].to_ascii_lowercase();
        let harmless = if name == "url" {
            let address = after.trim_start();
            fragments && address.strip_prefix(['"', '\'']).unwrap_or(address).starts_with('#')
        } else {
            name.is_empty() || CSS_FUNCTIONS.contains(&name.as_str())
        };
        if !harmless {
            return false;
        }
        rest = after;
    }

    true
}

/// The harmless declarations of a `style` attribute.
fn declarations(css: &str) -> String {
    let harmless = segments(css).into_iter().map(|(text, _)| text).filter(|text| is_harmless_css(text, false));

    harmless.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(";")
}

/// The harmless rules and declarations of a `style` element, which may name a part of the same document, as the sheet of
/// an exported icon names its gradients. A rule that isn't harmless goes with all it holds.
fn style_sheet(css: &str) -> String {
    let mut sheet = String::new();
    // How many blocks are open in the sheet, and in a rule that is left out.
    let (mut open, mut left_out) = (0, 0);
    for (text, end) in segments(css) {
        if end == Some('{') {
            if left_out > 0 || !is_harmless_rule(&text) {
                left_out += 1;
            } else {
                open += 1;
                sheet.push_str(&text);
                sheet.push('{');
            }
            continue;
        }
        if left_out > 0 {
            left_out -= usize::from(end == Some('}'));
            continue;
        }
        if open == 0 {
            continue;
        }
        if !text.is_empty() && is_harmless_css(&text, true) {
            sheet.push_str(&text);
            sheet.push(';');
        }
        if end == Some('}') {
            open -= 1;
            sheet.push('}');
        }
    }
    sheet.extend(std::iter::repeat_n('}', open));

    sheet
}

/// Whether what stands before a block is a selector, or the head of a rule of [`CSS_RULES`].
fn is_harmless_rule(head: &str) -> bool {
    let Some(rule) = head.strip_prefix('@') else {
        return is_harmless_css(head, false);
    };
    let end = rule.find(|character: char| !character.is_ascii_alphabetic() && character != '-').unwrap_or(rule.len());

    CSS_RULES.contains(&rule[..end].to_ascii_lowercase().as_str()) && is_harmless_css(rule, false)
}

/// The pieces of CSS between each `;`, `{` and `}` that stands in no string, comment or parenthesis, without its
/// comments, and with what ends each. A piece that ends inside a string or a parenthesis is none.
fn segments(css: &str) -> Vec<(String, Option<char>)> {
    let mut found = Vec::new();
    let mut held = String::new();
    let mut quote = None;
    let mut depth = 0usize;
    let mut rest = css;
    while let Some(character) = rest.chars().next() {
        if quote.is_none() && rest.starts_with("/*") {
            held.push(' ');
            rest = rest[2..].split_once("*/").map_or("", |(_, after)| after);
            continue;
        }
        rest = &rest[character.len_utf8()..];
        match character {
            _ if quote == Some(character) => quote = None,
            _ if quote.is_some() => {}
            '"' | '\'' => quote = Some(character),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' | '{' | '}' if depth == 0 => {
                found.push((held.trim().to_owned(), Some(character)));
                held.clear();
                continue;
            }
            _ => {}
        }
        held.push(character);
    }
    if quote.is_none() && depth == 0 {
        found.push((held.trim().to_owned(), None));
    }

    found
}

/// Writes `text` so that an XML and an HTML parser both read it as text.
fn escape(svg: &mut String, text: &str, attribute: bool) {
    for character in text.chars() {
        match character {
            '&' => svg.push_str("&amp;"),
            '<' => svg.push_str("&lt;"),
            '>' => svg.push_str("&gt;"),
            '"' if attribute => svg.push_str("&quot;"),
            // A parser reads these three as a space, or as a line break, unless they are written as numbers.
            '\r' => svg.push_str("&#13;"),
            '\n' if attribute => svg.push_str("&#10;"),
            '\t' if attribute => svg.push_str("&#9;"),
            _ => svg.push(character),
        }
    }
}
