//! Finds elements as a person names them: by role and name, by label, by text. The rules are Playwright's, which follow
//! the accessibility standards.

use std::collections::HashSet;

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId};
use serde::Deserialize;
use style::computed_values::visibility::T as Visibility;

/// One step of a locator. Each finds within what the one before it found, or keeps a part of that.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "by", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Step {
    Css { selector: String },
    Role { role: String, name: Option<String>, exact: bool },
    Text { text: String, exact: bool },
    Label { text: String, exact: bool },
    Placeholder { text: String, exact: bool },
    AltText { text: String, exact: bool },
    Title { text: String, exact: bool },
    TestId { id: String },
    HasText { text: String },
    HasNotText { text: String },
    Has { steps: Vec<Step> },
    Nth { index: i64 },
    /// The page in the iframe that was found.
    Frame,
}

fn attribute<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    let element = node.element_data()?;
    let given = element.attrs().iter().find(|one| &*one.name.local == name).map(|one| &*one.value);
    given.or_else(|| element.told.iter().find(|(told, _)| told == name).map(|(_, value)| &**value))
}

fn name_of(node: &Node) -> &str {
    node.element_data().map_or("", |element| &element.name.local)
}

/// Collapses each run of white space into one space.
pub fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fits(text: &str, wanted: &str, exact: bool) -> bool {
    if exact { squeezed(text) == squeezed(wanted) } else { squeezed(text).to_lowercase().contains(&squeezed(wanted).to_lowercase()) }
}

pub struct Finder<'doc> {
    pub document: &'doc BaseDocument,
    /// What a person typed or chose, which no attribute holds.
    pub values: &'doc std::collections::HashMap<NodeId, String>,
}

impl<'doc> Finder<'doc> {
    fn node(&self, id: NodeId) -> &'doc Node {
        self.document.get_node(id).expect("a found node is in the tree")
    }

    fn elements(&self, root: NodeId) -> Vec<NodeId> {
        let mut found = Vec::new();
        let mut rest: Vec<NodeId> = self.node(root).children.iter().rev().copied().collect();
        while let Some(id) = rest.pop() {
            let node = self.node(id);
            if matches!(node.data, NodeData::Element(_)) {
                found.push(id);
                rest.extend(node.children.iter().rev().copied());
            }
        }
        found
    }

    fn elements_of(&self, root: NodeId) -> Vec<NodeId> {
        self.document.dom_elements(root, false)
    }

    /// Every element that fits, in the order of the page.
    pub fn find(&self, steps: &[Step]) -> Result<Vec<NodeId>, String> {
        self.find_in(self.document.root_node().id, steps)
    }

    fn find_in(&self, root: NodeId, steps: &[Step]) -> Result<Vec<NodeId>, String> {
        let mut found = vec![root];
        for step in steps {
            match step {
                Step::HasText { text } => found.retain(|id| fits(&self.text(*id), text, false)),
                Step::HasNotText { text } => found.retain(|id| !fits(&self.text(*id), text, false)),
                Step::Has { steps } => {
                    let mut kept = Vec::new();
                    for id in found {
                        if !self.find_in(id, steps)?.is_empty() {
                            kept.push(id);
                        }
                    }
                    found = kept;
                }
                Step::Nth { index } => {
                    let size = i64::try_from(found.len()).unwrap_or(i64::MAX);
                    let at = if *index < 0 { size + index } else { *index };
                    found = usize::try_from(at).ok().and_then(|at| found.get(at).copied()).into_iter().collect();
                }
                _ => {
                    let mut next = Vec::new();
                    for scope in &found {
                        next.extend(self.within(*scope, step)?);
                    }
                    if found.len() > 1 {
                        let mut seen = HashSet::new();
                        next.retain(|id| seen.insert(*id));
                    }
                    found = next;
                }
            }
        }
        Ok(found)
    }

    fn within(&self, scope: NodeId, step: &Step) -> Result<Vec<NodeId>, String> {
        let holding = |attribute_name: &str, text: &str, exact: bool| {
            let mut all = self.elements(scope);
            all.retain(|id| attribute(self.node(*id), attribute_name).is_some_and(|value| fits(value, text, exact)));
            all
        };
        Ok(match step {
            Step::Css { selector } if blitz_dom::has_shadows() => self.document.query_piercing(scope, selector)?,
            Step::Css { selector } => self
                .document
                .query_selector_all_in(scope, selector)
                .map_err(|_| format!("`{selector}` is no CSS selector"))?
                .into_iter()
                .collect(),
            Step::TestId { id } => {
                let mut all = self.elements(scope);
                all.retain(|one| attribute(self.node(*one), "data-testid") == Some(id));
                all
            }
            Step::Placeholder { text, exact } => {
                let mut all = holding("placeholder", text, *exact);
                all.retain(|id| matches!(name_of(self.node(*id)), "input" | "textarea"));
                all
            }
            Step::AltText { text, exact } => holding("alt", text, *exact),
            Step::Title { text, exact } => holding("title", text, *exact),
            Step::Role { role, name, exact } => {
                let mut all = self.elements(scope);
                all.retain(|id| {
                    self.role(*id) == Some(role)
                        && !self.is_hidden(*id)
                        && name.as_ref().is_none_or(|name| fits(&self.name(*id), name, *exact))
                });
                all
            }
            Step::Label { text, exact } => {
                let mut all = self.elements(scope);
                all.retain(|id| {
                    let node = self.node(*id);
                    self.labelled_by(node).is_some_and(|name| fits(&name, text, *exact))
                        || attribute(node, "aria-label").is_some_and(|name| fits(name, text, *exact))
                        || (is_labelable(name_of(node))
                            && self.labels(*id).iter().any(|label| fits(&self.text(*label), text, *exact)))
                });
                all
            }
            Step::Text { text, exact } => {
                let mut found = Vec::new();
                self.smallest_with(scope, &squeezed(text), *exact, &mut found);
                found
            }
            // The session goes into the frame before it looks for what follows.
            Step::HasText { .. } | Step::HasNotText { .. } | Step::Has { .. } | Step::Nth { .. } | Step::Frame => Vec::new(),
        })
    }

    /// Adds the smallest elements that hold the text.
    fn smallest_with(&self, id: NodeId, text: &str, exact: bool, found: &mut Vec<NodeId>) {
        let node = self.node(id);
        if matches!(name_of(node), "script" | "style" | "noscript" | "head" | "template") {
            return;
        }
        let own = match name_of(node) {
            "input" if matches!(attribute(node, "type"), Some("submit" | "button" | "reset")) => {
                attribute(node, "value").unwrap_or_default().to_owned()
            }
            _ => self.text(id),
        };
        if !fits(&own, text, false) {
            return;
        }
        let before = found.len();
        for child in &node.children {
            if self.node(*child).is_element() {
                self.smallest_with(*child, text, exact, found);
            }
        }
        if found.len() == before && node.is_element() && fits(&own, text, exact) {
            found.push(id);
        }
    }

    /// The text an element holds, also what no person sees, without its scripts and styles.
    pub fn text(&self, id: NodeId) -> String {
        let mut text = String::new();
        self.push_text(id, &mut text);
        text
    }

    fn push_text(&self, id: NodeId, text: &mut String) {
        let node = self.node(id);
        if let Some(data) = node.text_data() {
            text.push_str(&data.content);
            return;
        }
        if matches!(name_of(node), "script" | "style" | "noscript" | "template") {
            return;
        }
        for child in &node.children {
            self.push_text(*child, text);
        }
    }

    /// The labels that name a control.
    pub fn labels(&self, id: NodeId) -> Vec<NodeId> {
        let node = self.node(id);
        let own = attribute(node, "id").filter(|own| !own.is_empty());
        let mut labels = Vec::new();
        if let Some(own) = own {
            for label in self.elements(self.document.root_node().id) {
                if name_of(self.node(label)) == "label" && attribute(self.node(label), "for") == Some(own) {
                    labels.push(label);
                }
            }
        }
        let mut up = node.parent;
        while let Some(holder) = up {
            let holder_node = self.node(holder);
            if name_of(holder_node) == "label" && attribute(holder_node, "for").is_none_or(|of| Some(of) == own) {
                let first = self.elements(holder).into_iter().find(|one| is_labelable(name_of(self.node(*one))) || self.node(*one).element_data().is_some_and(|element| element.is_formed));
                if first == Some(id) || attribute(holder_node, "for").is_some() {
                    labels.push(holder);
                }
            }
            up = holder_node.parent;
        }
        labels.dedup();
        labels
    }

    fn labelled_by(&self, node: &Node) -> Option<String> {
        let ids = attribute(node, "aria-labelledby")?;
        let texts: Vec<String> = ids
            .split_whitespace()
            .filter_map(|id| match node.containing_root() {
                Some(root) => self.elements_of(root.id).into_iter().find(|one| attribute(self.node(*one), "id") == Some(id)),
                None => self.document.get_element_by_id(id),
            })
            .map(|id| attribute(self.node(id), "aria-label").map_or_else(|| self.content_name(id, 0), ToOwned::to_owned))
            .collect();
        (!texts.is_empty()).then(|| squeezed(&texts.join(" ")))
    }

    /// Whether the element is kept from everyone: not drawn, or hidden from what reads the page out.
    pub fn is_hidden(&self, id: NodeId) -> bool {
        let mut at = Some(id);
        let mut first = true;
        while let Some(one) = at {
            let node = self.node(one);
            if node.is_element() {
                if first && !self.is_seen(node) {
                    return true;
                }
                if attribute(node, "aria-hidden") == Some("true") {
                    return true;
                }
                first = false;
            }
            at = node.parent;
        }
        false
    }

    fn is_seen(&self, node: &Node) -> bool {
        // The style engine gives no style to what stands in a `display: none`.
        node.primary_styles().is_some_and(|styles| {
            !styles.clone_display().is_none() && styles.clone_visibility() == Visibility::Visible
        })
    }

    /// Whether a person sees it: it has a box with a size and isn't hidden.
    pub fn is_visible(&self, id: NodeId) -> bool {
        let node = self.node(id);
        if !node.flags.is_in_document() || !self.is_seen(node) {
            return false;
        }
        if node.primary_styles().is_some_and(|styles| styles.clone_display().is_contents()) {
            return node.children.iter().any(|child| {
                let child_node = self.node(*child);
                if child_node.is_element() { self.is_visible(*child) } else { !child_node.is_whitespace_node() }
            });
        }
        self.document.get_client_bounding_rect(id).is_some_and(|rect| rect.width > 0.0 && rect.height > 0.0)
    }

    /// The element's role: the one it is given, or the one HTML gives it.
    pub fn role(&self, id: NodeId) -> Option<&'doc str> {
        let node = self.node(id);
        let given = attribute(node, "role")
            .and_then(|roles| roles.split_whitespace().next())
            .filter(|role| !matches!(*role, "none" | "presentation"));
        if given.is_some() {
            return given;
        }
        if attribute(node, "role").is_some_and(|role| !role.trim().is_empty()) {
            return None;
        }
        let has = |name: &str| attribute(node, name).is_some();
        let named = || has("aria-label") || has("aria-labelledby") || has("title");
        let inside = |tags: &[&str]| {
            let mut up = node.parent;
            while let Some(holder) = up {
                let holder_node = self.node(holder);
                if tags.contains(&name_of(holder_node)) {
                    return true;
                }
                up = holder_node.parent;
            }
            false
        };
        Some(match name_of(node) {
            "a" | "area" => {
                if !has("href") {
                    return None;
                }
                "link"
            }
            "article" => "article",
            "aside" => "complementary",
            "blockquote" => "blockquote",
            "button" => "button",
            "caption" => "caption",
            "code" => "code",
            "datalist" => "listbox",
            "dd" => "definition",
            "del" => "deletion",
            "details" | "fieldset" | "optgroup" | "address" | "hgroup" => "group",
            "dfn" | "dt" => "term",
            "dialog" => "dialog",
            "em" => "emphasis",
            "figure" => "figure",
            "footer" | "header" => {
                if inside(&["article", "aside", "main", "nav", "section"]) {
                    return None;
                }
                if name_of(node) == "footer" { "contentinfo" } else { "banner" }
            }
            "form" => {
                if !named() {
                    return None;
                }
                "form"
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
            "hr" => "separator",
            "html" => "document",
            "img" => {
                if attribute(node, "alt") == Some("") && !named() {
                    return None;
                }
                "img"
            }
            "svg" => "img",
            "input" => match attribute(node, "type").map(str::to_ascii_lowercase).as_deref() {
                Some("button" | "submit" | "reset" | "image") => "button",
                Some("checkbox") => "checkbox",
                Some("radio") => "radio",
                Some("range") => "slider",
                Some("number") => "spinbutton",
                Some("search") => if has("list") { "combobox" } else { "searchbox" },
                Some("hidden") => return None,
                Some("file") => "button",
                Some("color" | "date" | "month" | "week" | "time" | "datetime-local" | "password") => return None,
                _ => if has("list") { "combobox" } else { "textbox" },
            },
            "ins" => "insertion",
            "li" => "listitem",
            "main" => "main",
            "mark" => "mark",
            "math" => "math",
            "menu" | "ol" | "ul" => "list",
            "meter" => "meter",
            "nav" => "navigation",
            "option" => "option",
            "output" => "status",
            "p" => "paragraph",
            "progress" => "progressbar",
            "search" => "search",
            "section" => {
                if !named() {
                    return None;
                }
                "region"
            }
            "select" => {
                let many = has("multiple") || attribute(node, "size").and_then(|size| size.parse().ok()).unwrap_or(0) > 1;
                if many { "listbox" } else { "combobox" }
            }
            "strong" => "strong",
            "sub" => "subscript",
            "sup" => "superscript",
            "table" => "table",
            "tbody" | "tfoot" | "thead" => "rowgroup",
            "td" => "cell",
            "textarea" => "textbox",
            "th" => if attribute(node, "scope") == Some("row") { "rowheader" } else { "columnheader" },
            "time" => "time",
            "tr" => "row",
            _ => return None,
        })
    }

    /// What reads the page out calls the element.
    pub fn name(&self, id: NodeId) -> String {
        let node = self.node(id);
        if let Some(name) = self.labelled_by(node) {
            return name;
        }
        if let Some(name) = attribute(node, "aria-label").filter(|name| !name.trim().is_empty()) {
            return squeezed(name);
        }
        let tag = name_of(node);
        if is_labelable(tag) {
            let labels = self.labels(id);
            if !labels.is_empty() {
                let texts: Vec<String> = labels.iter().map(|label| self.content_name(*label, 0)).collect();
                return squeezed(&texts.join(" "));
            }
        }
        let first = |tag: &str| node.children.iter().copied().find(|child| name_of(self.node(*child)) == tag);
        let own = match tag {
            "input" => match attribute(node, "type") {
                Some("submit") => attribute(node, "value").unwrap_or("Submit").to_owned(),
                Some("reset") => attribute(node, "value").unwrap_or("Reset").to_owned(),
                Some("button") => attribute(node, "value").unwrap_or_default().to_owned(),
                Some("image") => attribute(node, "alt").or_else(|| attribute(node, "value")).unwrap_or("Submit").to_owned(),
                _ => String::new(),
            },
            "img" | "area" => attribute(node, "alt").unwrap_or_default().to_owned(),
            "fieldset" => first("legend").map(|legend| self.content_name(legend, 0)).unwrap_or_default(),
            "table" => first("caption").map(|caption| self.content_name(caption, 0)).unwrap_or_default(),
            "figure" => first("figcaption").map(|caption| self.content_name(caption, 0)).unwrap_or_default(),
            "svg" => first("title").map(|title| self.text(title)).unwrap_or_default(),
            _ if self.role(id).is_some_and(is_named_by_content) => self.content_name(id, 0),
            _ => String::new(),
        };
        let own = squeezed(&own);
        if !own.is_empty() {
            return own;
        }
        let rest = attribute(node, "title").filter(|title| !title.trim().is_empty());
        let hint = attribute(node, "placeholder").filter(|_| matches!(tag, "input" | "textarea"));
        rest.or(hint).map(squeezed).unwrap_or_default()
    }

    /// The name an element's content gives it: its texts, its pictures' and its controls'.
    fn content_name(&self, id: NodeId, depth: usize) -> String {
        let node = self.node(id);
        if let Some(data) = node.text_data() {
            return data.content.clone();
        }
        if depth > 0 {
            if !node.is_element() || !self.is_seen(node) || attribute(node, "aria-hidden") == Some("true") {
                return String::new();
            }
            if let Some(name) = attribute(node, "aria-label").filter(|name| !name.trim().is_empty()) {
                return name.to_owned();
            }
            match name_of(node) {
                "img" => return attribute(node, "alt").unwrap_or_default().to_owned(),
                "svg" => return self.name(id),
                "script" | "style" => return String::new(),
                "input" | "textarea" | "select" => return self.values.get(&id).cloned().unwrap_or_default(),
                _ => {}
            }
        }
        let mut name = String::new();
        for child in &node.children {
            let part = self.content_name(*child, depth + 1);
            // Blocks stand apart, and parts of one line don't.
            let apart = self.node(*child).primary_styles().is_some_and(|styles| !styles.clone_display().is_inline_flow());
            if apart {
                name.push(' ');
            }
            name.push_str(&part);
            if apart {
                name.push(' ');
            }
        }
        if name.trim().is_empty() && depth > 0 {
            return attribute(node, "title").unwrap_or_default().to_owned();
        }
        name
    }

    /// The element as a message names it, such as `<div class="sheet">`.
    pub fn described(&self, id: NodeId) -> String {
        let node = self.node(id);
        let mut text = format!("<{}", name_of(node));
        for name in ["id", "class", "type", "name", "href", "role", "aria-label"] {
            if let Some(value) = attribute(node, name) {
                let short: String = value.chars().take(60).collect();
                text.push_str(&format!(" {name}=\"{short}{}\"", if short.len() < value.len() { "…" } else { "" }));
            }
        }
        text.push('>');
        let inside = squeezed(&self.text(id));
        if !inside.is_empty() {
            let short: String = inside.chars().take(40).collect();
            text.push_str(&format!("{short}{}</{}>", if short.len() < inside.len() { "…" } else { "" }, name_of(node)));
        }
        text
    }

    /// What the page has in place of what a locator asked for, as a sentence, when that helps.
    pub fn instead_of(&self, steps: &[Step]) -> String {
        let root = self.document.root_node().id;
        let (kind, mut names): (String, Vec<String>) = match steps.iter().rev().find(|step| !matches!(step, Step::Nth { .. })) {
            Some(Step::Role { role, .. }) => {
                let all = self.elements(root);
                let fit = all.iter().filter(|id| self.role(**id) == Some(role) && !self.is_hidden(**id));
                (format!("{role}s"), fit.map(|id| self.name(*id)).collect())
            }
            Some(Step::Label { .. }) => {
                let all = self.elements(root);
                let fit = all.iter().filter(|id| is_labelable(name_of(self.node(**id))) && !self.is_hidden(**id));
                ("fields".to_owned(), fit.map(|id| self.name(*id)).collect())
            }
            Some(Step::Placeholder { .. }) => {
                let all = self.elements(root);
                let fit = all.iter().filter_map(|id| attribute(self.node(*id), "placeholder"));
                ("placeholders".to_owned(), fit.map(ToOwned::to_owned).collect())
            }
            Some(Step::TestId { .. }) => {
                let all = self.elements(root);
                let fit = all.iter().filter_map(|id| attribute(self.node(*id), "data-testid"));
                ("test ids".to_owned(), fit.map(ToOwned::to_owned).collect())
            }
            _ => return String::new(),
        };
        let more = names.len().saturating_sub(12);
        names.truncate(12);
        let quoted: Vec<String> = names.iter().map(|name| format!("{name:?}")).collect();
        match quoted.as_slice() {
            [] => format!(" The page has no {kind}."),
            [one] => format!(" The page has the {} {one}.", kind.trim_end_matches('s')),
            _ if more > 0 => format!(" The page has the {kind} {} and {more} more.", quoted.join(", ")),
            [first @ .., last] => format!(" The page has the {kind} {} and {last}.", first.join(", ")),
        }
    }
}

/// A locator as a message names it, such as `button "Pay"`.
pub fn described(steps: &[Step]) -> String {
    let mut text = String::new();
    for step in steps {
        let part = match step {
            Step::Css { selector } => format!("`{selector}`"),
            Step::Role { role, name: Some(name), .. } => format!("{role} {name:?}"),
            Step::Role { role, name: None, .. } => role.clone(),
            Step::Text { text, .. } => format!("text {text:?}"),
            Step::Label { text, .. } => format!("field {text:?}"),
            Step::Placeholder { text, .. } => format!("placeholder {text:?}"),
            Step::AltText { text, .. } => format!("picture {text:?}"),
            Step::Title { text, .. } => format!("title {text:?}"),
            Step::TestId { id } => format!("test id {id:?}"),
            Step::HasText { text: inside } => {
                text.push_str(&format!(" with the text {inside:?}"));
                continue;
            }
            Step::HasNotText { text: inside } => {
                text.push_str(&format!(" without the text {inside:?}"));
                continue;
            }
            Step::Has { steps } => {
                text.push_str(&format!(" with {}", described(steps)));
                continue;
            }
            Step::Frame => "page".to_owned(),
            Step::Nth { index } => {
                text.push_str(&match index {
                    0 => " (the first)".to_owned(),
                    -1 => " (the last)".to_owned(),
                    _ => format!(" (number {index})"),
                });
                continue;
            }
        };
        text = if text.is_empty() { part } else { format!("{part} in {text}") };
    }
    text
}

fn is_labelable(tag: &str) -> bool {
    matches!(tag, "button" | "input" | "meter" | "output" | "progress" | "select" | "textarea")
}

fn is_named_by_content(role: &str) -> bool {
    matches!(
        role,
        "button" | "cell" | "checkbox" | "columnheader" | "gridcell" | "heading" | "link" | "menuitem" | "menuitemcheckbox"
            | "menuitemradio" | "option" | "radio" | "row" | "rowheader" | "switch" | "tab" | "tooltip" | "treeitem"
    )
}

