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

/// The elements of SVG that are none of HTML's, which stand in an `<svg>`.
const SVG: &[&str] = &[
    "animate",
    "animateMotion",
    "animateTransform",
    "circle",
    "clipPath",
    "defs",
    "desc",
    "ellipse",
    "filter",
    "foreignObject",
    "g",
    "image",
    "line",
    "linearGradient",
    "marker",
    "mask",
    "metadata",
    "mpath",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "set",
    "stop",
    "svg",
    "switch",
    "symbol",
    "text",
    "textPath",
    "tspan",
    "use",
    "view",
];

/// What the browser calls the events it sends an element.
const EVENTS: &[&str] = &[
    "abort",
    "animationcancel",
    "animationend",
    "animationiteration",
    "animationstart",
    "auxclick",
    "beforeinput",
    "beforematch",
    "beforetoggle",
    "blur",
    "cancel",
    "canplay",
    "canplaythrough",
    "change",
    "click",
    "close",
    "command",
    "compositionend",
    "compositionstart",
    "compositionupdate",
    "contextmenu",
    "copy",
    "cuechange",
    "cut",
    "dblclick",
    "drag",
    "dragend",
    "dragenter",
    "dragleave",
    "dragover",
    "dragstart",
    "drop",
    "durationchange",
    "emptied",
    "ended",
    "error",
    "focus",
    "focusin",
    "focusout",
    "formdata",
    "fullscreenchange",
    "fullscreenerror",
    "gotpointercapture",
    "input",
    "invalid",
    "keydown",
    "keypress",
    "keyup",
    "load",
    "loadeddata",
    "loadedmetadata",
    "loadstart",
    "lostpointercapture",
    "mousedown",
    "mouseenter",
    "mouseleave",
    "mousemove",
    "mouseout",
    "mouseover",
    "mouseup",
    "paste",
    "pause",
    "play",
    "playing",
    "pointercancel",
    "pointerdown",
    "pointerenter",
    "pointerleave",
    "pointermove",
    "pointerout",
    "pointerover",
    "pointerrawupdate",
    "pointerup",
    "progress",
    "ratechange",
    "reset",
    "resize",
    "scroll",
    "scrollend",
    "scrollsnapchange",
    "securitypolicyviolation",
    "seeked",
    "seeking",
    "select",
    "selectionchange",
    "selectstart",
    "slotchange",
    "stalled",
    "submit",
    "suspend",
    "timeupdate",
    "toggle",
    "touchcancel",
    "touchend",
    "touchmove",
    "touchstart",
    "transitioncancel",
    "transitionend",
    "transitionrun",
    "transitionstart",
    "volumechange",
    "waiting",
    "wheel",
];

/// What the browser moves out of a `<p>`, which it ends before one of them.
const ENDS_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "dialog",
    "div",
    "dl",
    "fieldset",
    "figcaption",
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
    "hgroup",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "search",
    "section",
    "table",
    "ul",
];

/// Whether the name is one an app or a package gives an element of its own, as `<model-viewer>`, which takes any
/// attribute and sends any event.
#[must_use]
pub fn is_custom(name: &str) -> bool {
    name.contains('-')
}

/// Whether the element is one of SVG's alone.
#[must_use]
pub fn is_svg(name: &str) -> bool {
    SVG.contains(&name)
}

/// What is wrong with the name of an element, or none where HTML or SVG has it.
#[must_use]
pub fn wrong_element(name: &str) -> Option<String> {
    if element(name.as_bytes()).is_some() || is_svg(name) || is_custom(name) {
        return None;
    }
    let all = ELEMENTS.iter().map(|element| element.name).chain(SVG.iter().copied());
    let meant = nearest(name, all).map_or_else(
        || format!("write a component's name with a capital letter, as `<{}>`.", super::capitalized(name)),
        |near| format!("did you mean `<{near}>`?"),
    );

    Some(format!("`<{name}>` is not an HTML element: {meant}"))
}

/// What is wrong with an attribute the element doesn't take.
#[must_use]
pub fn wrong_attribute(element: &str, name: &str) -> String {
    let own = self::element(element.as_bytes()).map_or(&[][..], |element| element.attributes);
    let meant = nearest(name, GLOBAL.iter().chain(own).copied()).map_or_else(
        || format!("write one it lists, or `data-{name}` for your own data."),
        |near| format!("did you mean `{near}`?"),
    );

    format!("`<{element}>` has no attribute `{name}` in the HTML standard: {meant}")
}

/// What is wrong with the name of an event that `@on` hears, or none where the browser sends one.
#[must_use]
pub fn wrong_event(element: &str, event: &str) -> Option<String> {
    if EVENTS.contains(&event) || is_custom(element) || event.contains(['-', ':']) {
        return None;
    }
    let meant = nearest(event, EVENTS.iter().copied()).map(|near| format!(" Did you mean `@on{near}`?"));

    Some(format!("The browser sends no event `{event}`.{}", meant.unwrap_or_default()))
}

/// What is wrong with an element that stands in those of `above`, the outermost first, or none where the browser leaves
/// it there. It moves any other, so the page would not find what the view wrote.
#[must_use]
pub fn misplaced(name: &str, above: &[String]) -> Option<String> {
    let within = |wanted: &str| above.iter().any(|held| held == wanted);
    let parent = above.last().map(String::as_str).unwrap_or_default();
    if within("p") && ENDS_P.contains(&name) {
        return Some(format!(
            "`<{name}>` can't stand in a `<p>`, which the browser ends before it: write `<div>` in place of the `<p>`."
        ));
    }
    if matches!(name, "a" | "button" | "form") && within(name) {
        return Some(format!("`<{name}>` can't stand in another `<{name}>`, which the browser ends before it."));
    }
    let wanted: &[&str] = match name {
        "tr" => &["tbody", "thead", "tfoot"],
        "td" | "th" => &["tr"],
        "tbody" | "thead" | "tfoot" | "caption" | "colgroup" => &["table"],
        "col" => &["colgroup"],
        _ => &[],
    };
    let held = |held: &str| format!("`<{held}>`");
    if !parent.is_empty() && !wanted.is_empty() && !wanted.contains(&parent) {
        let wanted: Vec<String> = wanted.iter().map(|wanted| held(wanted)).collect();

        return Some(format!("`<{name}>` stands in {}, and here it is in `<{parent}>`.", wanted.join(" or ")));
    }
    let only: &[&str] = match parent {
        "table" => &["caption", "colgroup", "tbody", "thead", "tfoot", "template", "script", "style"],
        "tbody" | "thead" | "tfoot" => &["tr", "template", "script", "style"],
        "tr" => &["td", "th", "template", "script", "style"],
        _ => return None,
    };

    (!only.contains(&name)).then(|| {
        let own: Vec<String> = only.iter().take(only.len() - 3).map(|only| held(only)).collect();

        format!("A `<{parent}>` holds {} alone, and the browser moves this `<{name}>` out of it.", own.join(" and "))
    })
}

/// The one of `names` that `name` was most likely meant as, a letter or two away from it.
#[must_use]
pub fn nearest<'name>(name: &str, names: impl Iterator<Item = &'name str>) -> Option<&'name str> {
    let distance = |one: &str, two: &str| {
        let mut row: Vec<usize> = (0..=two.len()).collect();
        for (at, left) in one.bytes().enumerate() {
            let mut before = row[0];
            row[0] = at + 1;
            for (place, right) in two.bytes().enumerate() {
                let changed = before + usize::from(left != right);
                before = row[place + 1];
                row[place + 1] = changed.min(before + 1).min(row[place] + 1);
            }
        }

        row[two.len()]
    };
    let most = if name.len() < 4 { 1 } else { 2 };
    let near = names.map(|other| (distance(name, other), other)).min_by_key(|(away, _)| *away)?;

    (near.0 <= most).then_some(near.1)
}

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
pub fn value_end(source: &[u8], at: usize) -> Option<usize> {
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
    // SVG's own attributes are as many as its elements are, and a custom element says itself what it takes.
    if (is_svg(element) || is_custom(element)) && !attribute.starts_with("on") && !attribute.starts_with('@') {
        return Some(if attribute == "href" { Attribute::Url } else { Attribute::Text });
    }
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
    fn a_wrong_name_says_what_was_meant() {
        assert_eq!(
            wrong_element("buton").as_deref(),
            Some("`<buton>` is not an HTML element: did you mean `<button>`?")
        );
        assert!(wrong_element("order").is_some_and(|told| told.ends_with("as `<Order>`.")));
        assert!(["button", "path", "model-viewer"].iter().all(|name| wrong_element(name).is_none()));
        assert!(wrong_attribute("div", "clas").ends_with("did you mean `class`?"));
        assert!(wrong_event("button", "clik").is_some_and(|told| told.ends_with("Did you mean `@onclick`?")));
        assert!(wrong_event("button", "click").is_none() && wrong_event("x-chart", "drawn").is_none());
        assert_eq!(attribute_kind("circle", "cx"), Some(Attribute::Text));
        assert_eq!(attribute_kind("circle", "onclick"), None);
    }

    #[test]
    fn what_the_browser_moves_is_misplaced() {
        let in_ = |name: &str, above: &[&str]| {
            misplaced(name, &above.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>()).is_some()
        };

        assert!(in_("div", &["p", "span"]) && in_("a", &["a", "b"]) && in_("tr", &["table"]) && in_("div", &["tr"]));
        assert!(!in_("span", &["p"]) && !in_("tr", &["table", "tbody"]) && !in_("td", &[]) && !in_("a", &["p"]));
    }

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
