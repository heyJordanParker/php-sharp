//! The HTML elements a `.sharphtml` file writes and the attributes each takes, as WHATWG's HTML standard lists them. The
//! table is data in this one file, as TypeScript's `JSX.IntrinsicElements` is.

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
    Element { name, void: false, attributes }
}

const fn void(name: &'static str, attributes: &'static [&'static str]) -> Element {
    Element { name, void: true, attributes }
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
    tag("dialog", &["open"]),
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
];

/// The element written `name`, when HTML's standard lists one.
#[must_use]
pub fn element(name: &[u8]) -> Option<&'static Element> {
    ELEMENTS.iter().find(|element| element.name.as_bytes() == name)
}

/// How an attribute of the kind takes the expression `written`. A link takes a `Url`, or a template whose first text is
/// a path of this site, which no value in it can make a script or another site.
#[must_use]
pub fn kind_taking(kind: Attribute, written: &[u8]) -> Attribute {
    let written = written.trim_ascii();
    let is_path = matches!(written, [b'`', b'/', next, ..] if next.is_ascii_alphanumeric() || b"-_?#".contains(next));

    if kind == Attribute::Url && is_path && template_end(written, 0) == Some(written.len()) {
        Attribute::Text
    } else {
        kind
    }
}

/// Where the template that opens at `at` ends.
fn template_end(source: &[u8], at: usize) -> Option<usize> {
    let mut next = at + 1;
    loop {
        match source.get(next)? {
            b'\\' => next += 2,
            b'`' => return Some(next + 1),
            b'$' if source.get(next + 1) == Some(&b'{') => next = value_end(source, next + 2)?,
            _ => next += 1,
        }
    }
}

/// Where the value of a template that starts at `at` ends, after its `}`.
fn value_end(source: &[u8], at: usize) -> Option<usize> {
    let (mut next, mut depth) = (at, 0usize);
    loop {
        match source.get(next)? {
            b'`' => next = template_end(source, next)?,
            b'"' => {
                next += 1;
                while *source.get(next)? != b'"' {
                    next += if source[next] == b'\\' { 2 } else { 1 };
                }
                next += 1;
            }
            b'{' => (next, depth) = (next + 1, depth + 1),
            b'}' if depth == 0 => return Some(next + 1),
            b'}' => (next, depth) = (next + 1, depth - 1),
            _ => next += 1,
        }
    }
}

/// What the attribute `attribute` of the element `element` holds, or `None` when the element takes no such attribute.
/// `data-*` and `aria-*` take text on any element.
#[must_use]
pub fn attribute_kind(element: &str, attribute: &str) -> Option<Attribute> {
    let known = attribute.strip_prefix("data-").is_some_and(|rest| !rest.is_empty())
        || attribute.strip_prefix("aria-").is_some_and(|rest| !rest.is_empty())
        || GLOBAL.contains(&attribute)
        || self::element(element.as_bytes()).is_some_and(|element| element.attributes.contains(&attribute));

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_takes_a_template_that_starts_with_a_path_of_this_site() {
        let taken = |written: &str| kind_taking(Attribute::Url, written.as_bytes()) == Attribute::Text;

        assert!(taken("`/orders/${order.id}`"));
        assert!(taken("`/orders?of=${names.get(\"}\") ?? `a${1}`}`"));
        assert!(!taken("`/${path}`"));
        assert!(!taken("`//${host}/a`"));
        assert!(!taken("`${path}`"));
        assert!(!taken("`/a` == path ? link : `b`"));
    }
}
