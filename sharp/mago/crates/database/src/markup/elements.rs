//! The HTML elements a `.sharphtml` file writes and the attributes each takes, as WHATWG's HTML standard lists them, and the
//! SVG elements an icon or a chart is drawn with, as SVG 2 lists them. The table is data in this one file, as TypeScript's `JSX.IntrinsicElements` is.

/// What an attribute's value is.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Attribute {
    /// Text, escaped where the page prints it.
    Text,
    /// A boolean attribute, which is on when it is written and off when it is not.
    Flag,
    /// A link, which only a `Url` or a literal that runs no script holds: `href`, `src` and `action`.
    Url,
}

/// An HTML element.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Element {
    /// The tag's name.
    pub name: &'static str,
    /// Whether the element has no content and no closing tag.
    pub void: bool,
    /// The attributes the element takes besides the global ones.
    pub attributes: &'static [&'static str],
    /// Whether the element is SVG's, which takes the attributes SVG paints with.
    pub drawing: bool,
}

const GLOBAL: &[&str] = &[
    "accesskey",
    "autocapitalize",
    "autocorrect",
    "autofocus",
    "class",
    "contenteditable",
    "dir",
    "draggable",
    "enterkeyhint",
    "hidden",
    "id",
    "inert",
    "inputmode",
    "is",
    "itemid",
    "itemprop",
    "itemref",
    "itemscope",
    "itemtype",
    "lang",
    "nonce",
    "popover",
    "role",
    "slot",
    "spellcheck",
    "style",
    "tabindex",
    "title",
    "translate",
    "writingsuggestions",
];

const FLAGS: &[&str] = &[
    "allowfullscreen",
    "async",
    "autofocus",
    "autoplay",
    "checked",
    "controls",
    "default",
    "defer",
    "disabled",
    "formnovalidate",
    "hidden",
    "inert",
    "ismap",
    "itemscope",
    "loop",
    "multiple",
    "muted",
    "nomodule",
    "novalidate",
    "open",
    "playsinline",
    "readonly",
    "required",
    "reversed",
    "selected",
    "shadowrootclonable",
    "shadowrootdelegatesfocus",
    "shadowrootserializable",
];

const LINKS: &[&str] = &["href", "src", "action"];

const fn tag(name: &'static str, attributes: &'static [&'static str]) -> Element {
    Element { name, void: false, attributes, drawing: false }
}

const fn void(name: &'static str, attributes: &'static [&'static str]) -> Element {
    Element { name, void: true, attributes, drawing: false }
}

const fn drawing(name: &'static str, attributes: &'static [&'static str]) -> Element {
    Element { name, void: false, attributes, drawing: true }
}

const ELEMENTS: &[Element] = &[
    tag("html", &[]),
    tag("head", &[]),
    tag("title", &[]),
    void("base", &["href", "target"]),
    void(
        "link",
        &[
            "href",
            "crossorigin",
            "rel",
            "as",
            "media",
            "hreflang",
            "type",
            "sizes",
            "imagesrcset",
            "imagesizes",
            "referrerpolicy",
            "integrity",
            "blocking",
            "color",
            "disabled",
            "fetchpriority",
        ],
    ),
    void("meta", &["name", "http-equiv", "content", "charset", "media"]),
    tag("style", &["media", "blocking"]),
    tag("body", &[]),
    tag("article", &[]),
    tag("section", &[]),
    tag("nav", &[]),
    tag("aside", &[]),
    tag("h1", &[]),
    tag("h2", &[]),
    tag("h3", &[]),
    tag("h4", &[]),
    tag("h5", &[]),
    tag("h6", &[]),
    tag("hgroup", &[]),
    tag("header", &[]),
    tag("footer", &[]),
    tag("address", &[]),
    tag("p", &[]),
    void("hr", &[]),
    tag("pre", &[]),
    tag("blockquote", &["cite"]),
    tag("ol", &["reversed", "start", "type"]),
    tag("ul", &[]),
    tag("menu", &[]),
    tag("li", &["value"]),
    tag("dl", &[]),
    tag("dt", &[]),
    tag("dd", &[]),
    tag("figure", &[]),
    tag("figcaption", &[]),
    tag("main", &[]),
    tag("search", &[]),
    tag("div", &[]),
    tag("a", &["href", "target", "download", "ping", "rel", "hreflang", "type", "referrerpolicy"]),
    tag("em", &[]),
    tag("strong", &[]),
    tag("small", &[]),
    tag("s", &[]),
    tag("cite", &[]),
    tag("q", &["cite"]),
    tag("dfn", &[]),
    tag("abbr", &[]),
    tag("ruby", &[]),
    tag("rt", &[]),
    tag("rp", &[]),
    tag("data", &["value"]),
    tag("time", &["datetime"]),
    tag("code", &[]),
    tag("var", &[]),
    tag("samp", &[]),
    tag("kbd", &[]),
    tag("sub", &[]),
    tag("sup", &[]),
    tag("i", &[]),
    tag("b", &[]),
    tag("u", &[]),
    tag("mark", &[]),
    tag("bdi", &[]),
    tag("bdo", &[]),
    tag("span", &[]),
    void("br", &[]),
    void("wbr", &[]),
    tag("ins", &["cite", "datetime"]),
    tag("del", &["cite", "datetime"]),
    tag("picture", &[]),
    void("source", &["type", "media", "src", "srcset", "sizes", "width", "height"]),
    void(
        "img",
        &[
            "alt",
            "src",
            "srcset",
            "sizes",
            "crossorigin",
            "usemap",
            "ismap",
            "width",
            "height",
            "referrerpolicy",
            "decoding",
            "loading",
            "fetchpriority",
        ],
    ),
    tag(
        "iframe",
        &[
            "src",
            "srcdoc",
            "name",
            "sandbox",
            "allow",
            "allowfullscreen",
            "width",
            "height",
            "referrerpolicy",
            "loading",
        ],
    ),
    void("embed", &["src", "type", "width", "height"]),
    tag("object", &["data", "type", "name", "form", "width", "height"]),
    tag(
        "video",
        &[
            "src",
            "crossorigin",
            "poster",
            "preload",
            "autoplay",
            "playsinline",
            "loop",
            "muted",
            "controls",
            "width",
            "height",
        ],
    ),
    tag("audio", &["src", "crossorigin", "preload", "autoplay", "loop", "muted", "controls"]),
    void("track", &["default", "kind", "label", "src", "srclang"]),
    tag("map", &["name"]),
    void("area", &["alt", "coords", "shape", "href", "target", "download", "ping", "rel", "referrerpolicy"]),
    tag("table", &[]),
    tag("caption", &[]),
    tag("colgroup", &["span"]),
    void("col", &["span"]),
    tag("tbody", &[]),
    tag("thead", &[]),
    tag("tfoot", &[]),
    tag("tr", &[]),
    tag("td", &["colspan", "rowspan", "headers"]),
    tag("th", &["colspan", "rowspan", "headers", "scope", "abbr"]),
    tag(
        "form",
        &["accept-charset", "action", "autocomplete", "enctype", "method", "name", "novalidate", "target", "rel"],
    ),
    tag("label", &["for"]),
    void(
        "input",
        &[
            "accept",
            "alt",
            "autocomplete",
            "checked",
            "dirname",
            "disabled",
            "form",
            "formaction",
            "formenctype",
            "formmethod",
            "formnovalidate",
            "formtarget",
            "height",
            "list",
            "max",
            "maxlength",
            "min",
            "minlength",
            "multiple",
            "name",
            "pattern",
            "placeholder",
            "popovertarget",
            "popovertargetaction",
            "readonly",
            "required",
            "size",
            "src",
            "step",
            "type",
            "value",
            "width",
        ],
    ),
    tag(
        "button",
        &[
            "command",
            "commandfor",
            "disabled",
            "form",
            "formaction",
            "formenctype",
            "formmethod",
            "formnovalidate",
            "formtarget",
            "name",
            "popovertarget",
            "popovertargetaction",
            "type",
            "value",
        ],
    ),
    tag("select", &["autocomplete", "disabled", "form", "multiple", "name", "required", "size"]),
    tag("datalist", &[]),
    tag("optgroup", &["disabled", "label"]),
    tag("option", &["disabled", "label", "selected", "value"]),
    tag(
        "textarea",
        &[
            "autocomplete",
            "cols",
            "dirname",
            "disabled",
            "form",
            "maxlength",
            "minlength",
            "name",
            "placeholder",
            "readonly",
            "required",
            "rows",
            "wrap",
        ],
    ),
    tag("output", &["for", "form", "name"]),
    tag("progress", &["value", "max"]),
    tag("meter", &["value", "min", "max", "low", "high", "optimum"]),
    tag("fieldset", &["disabled", "form", "name"]),
    tag("legend", &[]),
    tag("details", &["name", "open"]),
    tag("summary", &[]),
    tag("dialog", &["closedby", "open"]),
    tag(
        "script",
        &[
            "src",
            "type",
            "nomodule",
            "async",
            "defer",
            "crossorigin",
            "integrity",
            "referrerpolicy",
            "blocking",
            "fetchpriority",
        ],
    ),
    tag("noscript", &[]),
    tag("template", &["shadowrootmode", "shadowrootdelegatesfocus", "shadowrootclonable", "shadowrootserializable"]),
    tag("slot", &["name"]),
    tag("canvas", &["width", "height"]),
    drawing("svg", &["xmlns", "viewBox", "width", "height", "preserveAspectRatio", "x", "y"]),
    drawing("g", &[]),
    drawing("path", &["d", "pathLength"]),
    drawing("circle", &["cx", "cy", "r", "pathLength"]),
    drawing("ellipse", &["cx", "cy", "rx", "ry", "pathLength"]),
    drawing("rect", &["x", "y", "width", "height", "rx", "ry", "pathLength"]),
    drawing("line", &["x1", "y1", "x2", "y2", "pathLength"]),
    drawing("polyline", &["points", "pathLength"]),
    drawing("polygon", &["points", "pathLength"]),
    drawing("text", &["x", "y", "dx", "dy", "rotate", "textLength", "lengthAdjust"]),
    drawing("tspan", &["x", "y", "dx", "dy", "rotate", "textLength", "lengthAdjust"]),
    drawing("desc", &[]),
    drawing("defs", &[]),
    drawing("symbol", &["viewBox", "preserveAspectRatio", "x", "y", "width", "height", "refX", "refY"]),
    drawing("use", &["href", "x", "y", "width", "height"]),
    drawing("linearGradient", &["x1", "y1", "x2", "y2", "gradientUnits", "gradientTransform", "spreadMethod", "href"]),
    drawing(
        "radialGradient",
        &["cx", "cy", "r", "fx", "fy", "fr", "gradientUnits", "gradientTransform", "spreadMethod", "href"],
    ),
    drawing("stop", &["offset"]),
    drawing("clipPath", &["clipPathUnits"]),
    drawing("mask", &["x", "y", "width", "height", "maskUnits", "maskContentUnits"]),
];

/// The attributes every SVG element takes besides HTML's global ones: how it is painted and placed.
const PRESENTATION: &[&str] = &[
    "clip-path",
    "clip-rule",
    "color",
    "dominant-baseline",
    "fill",
    "fill-opacity",
    "fill-rule",
    "font-family",
    "font-size",
    "font-weight",
    "mask",
    "opacity",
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
    "transform",
    "transform-origin",
    "vector-effect",
    "visibility",
];

/// The element written `name`, when HTML's standard lists one.
#[must_use]
pub fn element(name: &[u8]) -> Option<&'static Element> {
    ELEMENTS.iter().find(|element| element.name.as_bytes() == name)
}

/// What the attribute `attribute` of the element `element` holds, or `None` when the element takes no such attribute.
/// `data-*` and `aria-*` take text on any element.
#[must_use]
pub fn attribute_kind(element: &str, attribute: &str) -> Option<Attribute> {
    let known = attribute.strip_prefix("data-").is_some_and(|rest| !rest.is_empty())
        || attribute.strip_prefix("aria-").is_some_and(|rest| !rest.is_empty())
        || GLOBAL.contains(&attribute)
        || self::element(element.as_bytes()).is_some_and(|element| {
            element.attributes.contains(&attribute) || element.drawing && PRESENTATION.contains(&attribute)
        });

    if !known {
        return None;
    }

    if FLAGS.contains(&attribute) {
        Some(Attribute::Flag)
    } else if LINKS.contains(&attribute) {
        Some(Attribute::Url)
    } else {
        Some(Attribute::Text)
    }
}

/// Each attribute the element `element` takes, its own and the global ones, with what it holds.
pub fn attributes_of(element: &str) -> impl Iterator<Item = (&'static str, Attribute)> {
    let own = self::element(element.as_bytes()).map_or(&[][..], |element| element.attributes);

    GLOBAL.iter().chain(own).filter_map(move |name| attribute_kind(element, name).map(|kind| (*name, kind)))
}
