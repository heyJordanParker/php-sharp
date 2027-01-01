//! Takes the white space out of a view's markup that shows nothing in a page, as Svelte does, and writes the `<tbody>` a
//! browser adds on its own. The page the server sends then has the nodes the browser's program expects, and no more.

use super::Await;
use super::Element;
use super::Node;
use super::elements::is_block;
use super::elements::is_frame;

/// The nodes of a file, whose first and last white space stands beside no text of it.
pub(super) fn tidied(nodes: Vec<Node>) -> Vec<Node> {
    within(nodes, Around { edge: true, frame: false })
}

/// What holds the nodes.
#[derive(Clone, Copy)]
struct Around {
    /// White space at the start and at the end shows nothing.
    edge: bool,
    /// No white space shows.
    frame: bool,
}

/// What stands beside a text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beside {
    Edge,
    Block,
    Other,
}

fn is_hidden(node: &Node) -> bool {
    matches!(node, Node::Hidden(_) | Node::Code(_) | Node::Import(_) | Node::RenderMode(_) | Node::Problem { .. })
}

fn within(nodes: Vec<Node>, around: Around) -> Vec<Node> {
    let mut joined: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes {
        // What shows nothing stands between two texts that are one in the page.
        if let Node::Text(_, more) = &node
            && let Some(Node::Text(_, text)) = joined.iter_mut().rev().find(|node| !is_hidden(node))
        {
            text.extend_from_slice(more);
        } else {
            joined.push(inner(node));
        }
    }

    let beside: Vec<Option<Beside>> = joined
        .iter()
        .map(|node| match node {
            _ if is_hidden(node) => None,
            Node::Element(element) if is_block(&element.name) => Some(Beside::Block),
            _ => Some(Beside::Other),
        })
        .collect();
    let edge = if around.edge { Beside::Edge } else { Beside::Other };
    joined
        .into_iter()
        .enumerate()
        .filter_map(|(place, node)| {
            let Node::Text(at, text) = node else {
                return Some(node);
            };
            let before = beside[..place].iter().rev().find_map(|beside| *beside).unwrap_or(edge);
            let after = beside[place + 1..].iter().find_map(|beside| *beside).unwrap_or(edge);
            let text = collapsed(&text, before != Beside::Other, after != Beside::Other);
            let blank = around.frame && text.iter().all(u8::is_ascii_whitespace);

            (!text.is_empty() && !blank).then_some(Node::Text(at, text))
        })
        .collect()
}

/// The node with the white space inside it taken out.
fn inner(node: Node) -> Node {
    let block = |nodes| within(nodes, Around { edge: true, frame: false });
    match node {
        Node::If { at, branches, otherwise } => Node::If {
            at,
            branches: branches.into_iter().map(|(condition, body)| (condition, block(body))).collect(),
            otherwise: otherwise.map(block),
        },
        Node::For { at, header, body } => Node::For { at, header, body: block(body) },
        Node::Match { at, subject, arms } => {
            Node::Match { at, subject, arms: arms.into_iter().map(|(pattern, body)| (pattern, block(body))).collect() }
        }
        Node::Await(waited) => Node::Await(Await {
            body: block(waited.body),
            loading: waited.loading.map(block),
            catch: waited.catch.map(block),
            ..waited
        }),
        Node::Element(element) => Node::Element(inside(element)),
        node => node,
    }
}

fn inside(mut element: Element) -> Element {
    if matches!(element.name.as_str(), "pre" | "textarea" | "script" | "style") {
        return element;
    }
    let component = element.name.starts_with(|first: char| first.is_ascii_uppercase());
    let frame = is_frame(&element.name);
    let around = Around { edge: component || frame || is_block(&element.name), frame };
    element.children = within(element.children, around);
    for (_, nodes) in &mut element.slots {
        *nodes = within(std::mem::take(nodes), around);
    }
    if element.name == "table" {
        element.children = with_body(element.children);
    }

    element
}

/// The children of a `<table>` with each run of its rows in a `<tbody>`, where a browser puts them.
fn with_body(nodes: Vec<Node>) -> Vec<Node> {
    let mut held = Vec::with_capacity(nodes.len());
    for node in nodes {
        if !is_row(&node) {
            held.push(node);
            continue;
        }
        match held.last_mut() {
            Some(Node::Element(body))
                if body.name == "tbody" && body.attributes.is_empty() && body.at == usize::MAX =>
            {
                body.children.push(node);
            }
            _ => held.push(Node::Element(Element {
                at: usize::MAX,
                name: "tbody".into(),
                attributes: Vec::new(),
                children: vec![node],
                slots: Vec::new(),
                is_single: false,
            })),
        }
    }
    for node in &mut held {
        if let Node::Element(body) = node
            && body.at == usize::MAX
        {
            body.at = body.children.first().map_or(0, place);
        }
    }

    held
}

fn place(node: &Node) -> usize {
    match node {
        Node::Text(at, _) => *at,
        Node::Element(element) => element.at,
        Node::Await(waited) => waited.at,
        Node::If { at, .. } | Node::For { at, .. } | Node::Match { at, .. } | Node::Problem { at, .. } => *at,
        Node::Expression(range)
        | Node::Code(range)
        | Node::Import(range)
        | Node::Hidden(range)
        | Node::RenderMode(range) => range.0,
    }
}

/// Whether the node is a row of a table, or gives rows: a loop over components gives those too.
fn is_row(node: &Node) -> bool {
    fn any(nodes: &[Node], component: bool) -> bool {
        nodes.iter().any(|node| match node {
            Node::Element(element) => element.name == "tr" || component && is_component(&element.name),
            Node::For { body, .. } => any(body, true),
            Node::If { branches, otherwise, .. } => {
                branches.iter().any(|(_, body)| any(body, component))
                    || otherwise.as_ref().is_some_and(|body| any(body, component))
            }
            Node::Match { arms, .. } => arms.iter().any(|(_, body)| any(body, component)),
            Node::Await(waited) => any(&waited.body, component),
            _ => false,
        })
    }

    any(std::slice::from_ref(node), false)
}

fn is_component(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_uppercase())
}

/// `text` with each run of white space as one space, and none at a side that shows none.
fn collapsed(text: &[u8], start: bool, end: bool) -> Vec<u8> {
    let mut held = Vec::with_capacity(text.len());
    for &byte in text {
        if !byte.is_ascii_whitespace() {
            held.push(byte);
        } else if !(held.is_empty() && start) && held.last() != Some(&b' ') {
            held.push(b' ');
        }
    }
    if end && held.last() == Some(&b' ') {
        held.pop();
    }

    held
}
