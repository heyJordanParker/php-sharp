//! The part of ext/dom that reads XML: `DOMDocument`, `DOMElement`, `DOMText` and `DOMNodeList`. A document's nodes
//! stand in one tree, and each object holds its tree and its place in it.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use roxmltree::NodeType;
use roxmltree::ParsingOptions;

use super::intl;
use super::reflection_class::passed;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::compiled;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Call;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

enum Kind {
    Document,
    Element(String, Vec<(String, String)>),
    Text(String),
    Comment(String),
    Instruction(String),
}

struct Node {
    kind: Kind,
    parent: Option<usize>,
    children: Vec<usize>,
}

/// A document's nodes, the document itself first.
struct Tree(Vec<Node>);

type Shared = Rc<RefCell<Tree>>;

/// What a `DOMDocument` holds, which `load` puts another tree in.
struct Document(RefCell<Shared>);

/// What a `DOMElement` or a `DOMText` holds.
struct Place(Shared, usize);

/// What a `DOMNodeList` holds: the elements of a name below a node, found each time the list is read.
struct List(Shared, usize, Vec<u8>);

static DOCUMENT: Table = Table::built_in::<Document>();
static ELEMENT: Table = Table::built_in::<Place>();
static TEXT: Table = Table::built_in::<Place>();
static LIST: Table = Table::built_in::<List>();

const NODE_METHODS: [(&[u8], Call); 3] =
    [(b"__get", get), (b"getElementsByTagName", get_elements_by_tag_name), (b"cloneNode", clone_node)];

pub(crate) static DOCUMENT_CLASS: BuiltIn = BuiltIn {
    name: b"DOMDocument",
    table: &DOCUMENT,
    make: construct,
    methods: &[
        NODE_METHODS[0],
        NODE_METHODS[1],
        (b"load", load),
        (b"loadXML", load_xml),
        (b"normalizeDocument", normalize_document),
    ],
    statics: &[],
};

pub(crate) static ELEMENT_CLASS: BuiltIn = BuiltIn {
    name: b"DOMElement",
    table: &ELEMENT,
    make: refused,
    methods: &[
        NODE_METHODS[0],
        NODE_METHODS[1],
        NODE_METHODS[2],
        (b"getAttribute", get_attribute),
        (b"hasAttribute", has_attribute),
        (b"removeChild", remove_child),
    ],
    statics: &[],
};

pub(crate) static TEXT_CLASS: BuiltIn =
    BuiltIn { name: b"DOMText", table: &TEXT, make: refused, methods: &[NODE_METHODS[0]], statics: &[] };

pub(crate) static LIST_CLASS: BuiltIn = BuiltIn {
    name: b"DOMNodeList",
    table: &LIST,
    make: refused,
    methods: &[(b"__get", list_get), (b"count", length), (b"item", item), (b"getIterator", get_iterator)],
    statics: &[],
};

impl Tree {
    fn empty() -> Self {
        Tree(vec![Node { kind: Kind::Document, parent: None, children: Vec::new() }])
    }

    fn add(&mut self, kind: Kind, parent: Option<usize>) -> usize {
        let at = self.0.len();
        self.0.push(Node { kind, parent, children: Vec::new() });
        if let Some(parent) = parent {
            self.0[parent].children.push(at);
        }

        at
    }

    fn parse(source: &[u8]) -> Result<Self, String> {
        let source = std::str::from_utf8(source).map_err(|error| error.to_string())?;
        let options = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
        let parsed = roxmltree::Document::parse_with_options(source, options).map_err(|error| error.to_string())?;
        let mut tree = Tree::empty();
        let mut places: crate::seeded::HashMap<_, _> = std::iter::once((parsed.root().id(), 0)).collect();
        for node in parsed.root().descendants().skip(1) {
            let kind = match node.node_type() {
                NodeType::Element => {
                    let attributes = node.attributes().map(|held| (held.name().to_owned(), held.value().to_owned()));
                    Kind::Element(node.tag_name().name().to_owned(), attributes.collect())
                }
                NodeType::Text => Kind::Text(node.text().unwrap_or_default().to_owned()),
                NodeType::Comment => Kind::Comment(node.text().unwrap_or_default().to_owned()),
                NodeType::PI => Kind::Instruction(node.pi().and_then(|held| held.value).unwrap_or_default().to_owned()),
                NodeType::Root => continue,
            };
            let parent = node.parent().and_then(|parent| places.get(&parent.id()).copied());
            places.insert(node.id(), tree.add(kind, parent));
        }

        Ok(tree)
    }

    /// The nodes below `at`, in the document's order.
    fn below(&self, at: usize) -> impl Iterator<Item = usize> {
        let mut waiting: Vec<usize> = self.0[at].children.iter().rev().copied().collect();

        std::iter::from_fn(move || {
            let next = waiting.pop()?;
            waiting.extend(self.0[next].children.iter().rev());

            Some(next)
        })
    }

    fn named(&self, at: usize, wanted: &[u8]) -> impl Iterator<Item = usize> {
        self.below(at).filter(move |&held| {
            matches!(&self.0[held].kind, Kind::Element(name, _) if wanted == b"*" || name.as_bytes() == wanted)
        })
    }

    /// PHP's `nodeValue`: a node's own text, or all the text below an element.
    fn value(&self, at: usize) -> String {
        match &self.0[at].kind {
            Kind::Text(held) | Kind::Comment(held) | Kind::Instruction(held) => held.clone(),
            Kind::Document | Kind::Element(..) => {
                let texts = self.below(at).filter_map(|held| match &self.0[held].kind {
                    Kind::Text(text) => Some(text.as_str()),
                    _ => None,
                });

                texts.collect()
            }
        }
    }

    fn copy(&mut self, at: usize, deep: bool) -> usize {
        let kind = match &self.0[at].kind {
            Kind::Document => Kind::Document,
            Kind::Element(name, attributes) => Kind::Element(name.clone(), attributes.clone()),
            Kind::Text(held) => Kind::Text(held.clone()),
            Kind::Comment(held) => Kind::Comment(held.clone()),
            Kind::Instruction(held) => Kind::Instruction(held.clone()),
        };
        let copy = self.add(kind, None);
        if deep {
            let mut waiting = vec![(at, copy)];
            while let Some((from, to)) = waiting.pop() {
                for child in self.0[from].children.clone() {
                    let copied = self.copy(child, false);
                    self.0[copied].parent = Some(to);
                    self.0[to].children.push(copied);
                    waiting.push((child, copied));
                }
            }
        }

        copy
    }

    /// Joins each run of texts below the document into one.
    fn normalize(&mut self) {
        for at in 0..self.0.len() {
            let mut kept: Vec<usize> = Vec::new();
            for child in std::mem::take(&mut self.0[at].children) {
                if let Some(&last) = kept.last()
                    && let Kind::Text(more) = &self.0[child].kind
                    && matches!(self.0[last].kind, Kind::Text(_))
                {
                    let more = more.clone();
                    if let Kind::Text(text) = &mut self.0[last].kind {
                        text.push_str(&more);
                    }
                    continue;
                }
                kept.push(child);
            }
            self.0[at].children = kept;
        }
    }
}

/// The object of the node at a place.
fn object(tree: &Shared, at: usize) -> Mixed {
    let table = if matches!(tree.borrow().0[at].kind, Kind::Element(..)) { &ELEMENT } else { &TEXT };

    Mixed::Object(Reference::built_in(table, Place(Rc::clone(tree), at)))
}

fn node(tree: &Shared, at: usize) -> Words {
    Words::new(object(tree, at))
}

/// The tree and the place a value holds, where it is a node.
fn place(value: &Mixed) -> Option<(Shared, usize)> {
    let Mixed::Object(object) = value else {
        return None;
    };
    if let Some(document) = object.held_by::<Document>(&DOCUMENT) {
        return Some((Rc::clone(&document.0.borrow()), 0));
    }
    let held = object.held_by::<Place>(&ELEMENT).or_else(|| object.held_by::<Place>(&TEXT))?;

    Some((Rc::clone(&held.0), held.1))
}

/// Runs `answer` on the node a method is called on, and on the arguments after it.
///
/// # Safety
///
/// As a method's call.
unsafe fn method(
    arguments: *const Words,
    count: usize,
    answer: impl FnOnce(&Mixed, Shared, usize, &[Mixed]) -> Words,
) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let (Some(object), Some(rest)) = (values.first(), values.get(1..)) else {
        panic!("a method of a node runs on its object");
    };
    let Some((tree, at)) = place(object) else {
        panic!("a method of a node runs on its object");
    };

    answer(object, tree, at, rest)
}

fn string(value: Option<&Mixed>) -> Vec<u8> {
    value.map_or_else(Vec::new, |value| compiled::text(value).to_vec())
}

fn null() -> Words {
    Words::new(Mixed::Null)
}

/// What a read of a property the class does not have gives.
fn undefined(object: &Mixed, name: &[u8]) -> Words {
    let class = names::class_of(object, b"");
    let (class, name) = (String::from_utf8_lossy(&class), String::from_utf8_lossy(name));
    names::warn(&format!("Undefined property: {class}::${name}"));

    null()
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let tree = Rc::new(RefCell::new(Tree::empty()));

    Words::new(Mixed::Object(Reference::built_in(&DOCUMENT, Document(RefCell::new(tree)))))
}

unsafe extern "C" fn refused(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));

    intl::thrown(b"error", "A program makes no node of its own yet: a DOMDocument gives them as it reads XML")
}

unsafe extern "C" fn get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Mixed, tree: Shared, at: usize, rest: &[Mixed]| {
        let name = string(rest.first());
        let held = tree.borrow();
        let first = |element: bool| {
            let mut found = held.0[at].children.iter().copied();

            found.find(|&child| !element || matches!(held.0[child].kind, Kind::Element(..)))
        };
        match name.as_slice() {
            b"documentElement" if at == 0 => first(true).map_or_else(null, |found| node(&tree, found)),
            b"firstChild" => first(false).map_or_else(null, |found| node(&tree, found)),
            b"nodeValue" if at == 0 => null(),
            b"nodeValue" | b"textContent" => text(held.value(at).as_bytes()),
            _ => undefined(object, &name),
        }
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

/// Puts the tree of `source` in the document, or warns as `method` and gives false.
fn read(object: &Mixed, source: &[u8], method: &str) -> Words {
    let Mixed::Object(held) = object else {
        panic!("a method of DOMDocument runs on its object");
    };
    let Some(document) = held.held_by::<Document>(&DOCUMENT) else {
        panic!("a method of DOMDocument runs on its object");
    };
    match Tree::parse(source) {
        Ok(tree) => {
            *document.0.borrow_mut() = Rc::new(RefCell::new(tree));
            Words::new(Mixed::Bool(true))
        }
        Err(why) => {
            names::warn(&format!("DOMDocument::{method}(): {why} in Entity"));
            Words::new(Mixed::Bool(false))
        }
    }
}

unsafe extern "C" fn load_xml(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Mixed, _: Shared, _: usize, rest: &[Mixed]| {
        let source = string(rest.first());
        if source.is_empty() {
            return intl::thrown(b"ValueError", "DOMDocument::loadXML(): Argument #1 ($source) must not be empty");
        }

        read(object, &source, "loadXML")
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn load(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Mixed, _: Shared, _: usize, rest: &[Mixed]| {
        let path = string(rest.first());
        if path.is_empty() {
            return intl::thrown(b"ValueError", "DOMDocument::load(): Argument #1 ($filename) must not be empty");
        }
        let file = <std::ffi::OsStr as crate::system::OsStrExt>::from_bytes(&path);
        match crate::system::fs::read(file) {
            Ok(source) => read(object, &source, "load"),
            Err(why) => {
                let path = String::from_utf8_lossy(&path);
                names::warn(&format!("DOMDocument::load(): I/O warning : failed to load \"{path}\": {why}"));
                Words::new(Mixed::Bool(false))
            }
        }
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn normalize_document(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, tree: Shared, _: usize, _: &[Mixed]| {
        tree.borrow_mut().normalize();
        null()
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn get_elements_by_tag_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, tree: Shared, at: usize, rest: &[Mixed]| {
        let list = List(tree, at, string(rest.first()));
        Words::new(Mixed::Object(Reference::built_in(&LIST, list)))
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn clone_node(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, tree: Shared, at: usize, rest: &[Mixed]| {
        let deep = rest.first().is_some_and(Mixed::to_bool);
        let copy = tree.borrow_mut().copy(at, deep);
        node(&tree, copy)
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

fn attribute(tree: &Shared, at: usize, wanted: &[u8]) -> Option<String> {
    let held = tree.borrow();
    let Kind::Element(_, attributes) = &held.0[at].kind else {
        return None;
    };

    attributes.iter().find(|(name, _)| name.as_bytes() == wanted).map(|(_, value)| value.clone())
}

unsafe extern "C" fn get_attribute(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, tree: Shared, at: usize, rest: &[Mixed]| {
        text(attribute(&tree, at, &string(rest.first())).unwrap_or_default().as_bytes())
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn has_attribute(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, tree: Shared, at: usize, rest: &[Mixed]| {
        Words::new(Mixed::Bool(attribute(&tree, at, &string(rest.first())).is_some()))
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn remove_child(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, tree: Shared, at: usize, rest: &[Mixed]| {
        let child = rest
            .first()
            .and_then(place)
            .filter(|(held, child)| Rc::ptr_eq(held, &tree) && tree.borrow().0[*child].parent == Some(at));
        let Some((_, child)) = child else {
            return intl::thrown(b"domexception", "Not Found Error");
        };
        let mut held = tree.borrow_mut();
        held.0[at].children.retain(|&kept| kept != child);
        held.0[child].parent = None;
        drop(held);

        node(&tree, child)
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

/// Runs `answer` on the list a method is called on, and on the arguments after it.
///
/// # Safety
///
/// As a method's call.
unsafe fn listed(
    arguments: *const Words,
    count: usize,
    answer: impl FnOnce(&Mixed, &List, &[Mixed]) -> Words,
) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let (Some(object @ Mixed::Object(held)), Some(rest)) = (values.first(), values.get(1..)) else {
        panic!("a method of DOMNodeList runs on its object");
    };
    let Some(list) = held.held_by::<List>(&LIST) else {
        panic!("a method of DOMNodeList runs on its object");
    };

    answer(object, list, rest)
}

unsafe extern "C" fn list_get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |object: &Mixed, list: &List, rest: &[Mixed]| {
        let name = string(rest.first());
        if name != b"length" {
            return undefined(object, &name);
        }
        counted(list)
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { listed(arguments, count, answer) }
}

fn counted(list: &List) -> Words {
    let found = list.0.borrow().named(list.1, &list.2).count();

    Words::new(Mixed::Int(i64::try_from(found).unwrap_or(i64::MAX)))
}

unsafe extern "C" fn length(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    unsafe { listed(arguments, count, |_, list, _| counted(list)) }
}

unsafe extern "C" fn item(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, list: &List, rest: &[Mixed]| {
        let wanted = usize::try_from(rest.first().map_or(0, compiled::int)).ok();
        let found = wanted.and_then(|wanted| list.0.borrow().named(list.1, &list.2).nth(wanted));

        found.map_or_else(null, |found| node(&list.0, found))
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { listed(arguments, count, answer) }
}

/// What a `foreach` walks: the elements the list holds as the loop starts.
unsafe extern "C" fn get_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &Mixed, list: &List, _: &[Mixed]| {
        let tree = list.0.borrow();
        let nodes = tree.named(list.1, &list.2).map(|at| object(&list.0, at));

        Words::new(Mixed::Array(Array::list(nodes)))
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { listed(arguments, count, answer) }
}
