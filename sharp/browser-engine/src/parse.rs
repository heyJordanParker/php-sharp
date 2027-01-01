//! Reads a page's HTML into the document, and stops at each script, which runs with what stands before it.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};

use blitz_dom::node::Attribute;
use blitz_dom::{BaseDocument, DocumentMutator, NodeId};
use html5ever::QualName;
use markup5ever::TokenizerResult;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Tokenizer, TokenizerOpts};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeBuilder, TreeBuilderOpts, TreeSink};

/// The tree the parser writes. It holds the document's mutator between two scripts, so a style sheet is read once whole.
struct Sink {
    document: *mut BaseDocument,
    /// What holds the parsed tree: the document, or a fragment outside of it.
    root: NodeId,
    mutator: RefCell<Option<DocumentMutator<'static>>>,
    quirks: Cell<bool>,
    line: Cell<u64>,
    script_line: Cell<u64>,
    /// The elements the browser marks or waits for.
    marked: RefCell<Vec<NodeId>>,
    /// Whether a `<template shadowrootmode>` makes a shadow tree, and the root each one made.
    makes_shadows: bool,
    shadows: RefCell<Vec<(NodeId, NodeId)>>,
}

impl Sink {
    fn new(document: *mut BaseDocument, root: NodeId) -> Self {
        Self {
            document,
            root,
            mutator: RefCell::new(None),
            quirks: Cell::new(false),
            line: Cell::new(1),
            script_line: Cell::new(1),
            marked: RefCell::default(),
            makes_shadows: false,
            shadows: RefCell::default(),
        }
    }

    fn with<T>(&self, run: impl FnOnce(&mut DocumentMutator<'static>) -> T) -> T {
        let mut held = self.mutator.borrow_mut();
        // SAFETY: the page owns the document for longer than its parser, and nothing else borrows it while `feed` runs:
        // a script runs only after `release`.
        let mutator = held.get_or_insert_with(|| unsafe { &mut *self.document }.mutate());
        run(mutator)
    }

    fn release(&self) {
        self.mutator.borrow_mut().take();
        // SAFETY: as in `with`.
        unsafe { &mut *self.document }.is_changed_inside();
    }

    fn text_into(mutator: &mut DocumentMutator, last: Option<NodeId>, text: &str) -> Option<NodeId> {
        if last.is_some_and(|last| mutator.append_text_to_node(last, text).is_ok()) {
            return None;
        }
        Some(mutator.create_text_node(text))
    }
}

fn attributes(given: Vec<html5ever::Attribute>) -> Vec<Attribute> {
    given.into_iter().map(|one| Attribute { name: one.name, value: one.value.to_string() }).collect()
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Self;
    type ElemName<'a> = &'a QualName;

    fn finish(self) -> Self {
        self
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        self.root
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> &'a QualName {
        // SAFETY: as in `with`. The parser compares the name before it changes the tree again.
        let node = unsafe { &*self.document }.get_node(*target).expect("the parser's node is in the tree");
        &node.element_data().expect("the parser names elements").name
    }

    fn create_element(&self, name: QualName, given: Vec<html5ever::Attribute>, _: ElementFlags) -> NodeId {
        if &*name.local == "script" {
            self.script_line.set(self.line.get());
        }
        let marked = matches!(&*name.local, "img" | "link" | "style" | "iframe" | "input" | "textarea")
            || given.iter().any(|one| &*one.name.local == "contenteditable");
        let id = self.with(|mutator| mutator.create_element(name, attributes(given)));
        if marked {
            self.marked.borrow_mut().push(id);
        }
        id
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.with(|mutator| mutator.create_comment_node(&text))
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> NodeId {
        self.with(|mutator| mutator.create_comment_node(""))
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        self.with(|mutator| {
            let added = match child {
                NodeOrText::AppendNode(id) => Some(id),
                NodeOrText::AppendText(text) => Self::text_into(mutator, mutator.last_child_id(*parent), &text),
            };
            if let Some(added) = added {
                mutator.dom_append(*parent, added);
            }
        });
    }

    fn append_before_sibling(&self, sibling: &NodeId, child: NodeOrText<NodeId>) {
        self.with(|mutator| {
            let added = match child {
                NodeOrText::AppendNode(id) => Some(id),
                NodeOrText::AppendText(text) => {
                    Self::text_into(mutator, mutator.previous_sibling_id(*sibling), &text)
                }
            };
            if let Some(added) = added {
                mutator.insert_nodes_before(*sibling, &[added]);
            }
        });
    }

    fn append_based_on_parent_node(&self, element: &NodeId, before: &NodeId, child: NodeOrText<NodeId>) {
        if self.with(|mutator| mutator.node_has_parent(*element)) {
            self.append_before_sibling(element, child);
        } else {
            self.append(before, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        if let Some((_, root)) = self.shadows.borrow().iter().find(|(template, _)| template == target) {
            return *root;
        }
        self.with(|mutator| mutator.template_contents(*target))
    }

    fn allow_declarative_shadow_roots(&self, _: &NodeId) -> bool {
        self.makes_shadows
    }

    fn attach_declarative_shadow(&self, host: &NodeId, template: &NodeId, given: &[html5ever::Attribute]) -> bool {
        // SAFETY: as in `with`.
        if unsafe { &*self.document }.get_node(*host).is_none_or(|node| node.shadow_root_id().is_some()) {
            return false;
        }
        let is_closed = given.iter().any(|one| &*one.name.local == "shadowrootmode" && one.value.as_ref() == "closed");
        let root = self.with(|mutator| mutator.attach_shadow(*host, is_closed));
        self.shadows.borrow_mut().push((*template, root));
        true
    }

    fn same_node(&self, one: &NodeId, other: &NodeId) -> bool {
        one == other
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.quirks.set(mode == QuirksMode::Quirks);
    }

    fn add_attrs_if_missing(&self, target: &NodeId, given: Vec<html5ever::Attribute>) {
        self.with(|mutator| mutator.add_attrs_if_missing(*target, attributes(given)));
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.with(|mutator| mutator.remove_node(*target));
    }

    fn reparent_children(&self, from: &NodeId, to: &NodeId) {
        self.with(|mutator| mutator.reparent_children(*from, *to));
    }

    fn set_current_line(&self, line: u64) {
        self.line.set(line);
    }
}

fn options() -> TreeBuilderOpts {
    TreeBuilderOpts { scripting_enabled: true, drop_doctype: true, ..TreeBuilderOpts::default() }
}

/// A page's parser, which `document.write` may hand more text while a script runs.
pub struct Parser {
    tokenizer: Tokenizer<TreeBuilder<NodeId, Sink>>,
    input: BufferQueue,
}

impl Parser {
    /// # Safety
    ///
    /// `document` outlives the parser, and nothing borrows it while `next_script` runs.
    pub unsafe fn new(document: *mut BaseDocument, html: &str) -> Self {
        // SAFETY: the caller's contract above.
        let mut sink = Sink::new(document, unsafe { &*document }.root_node().id);
        sink.makes_shadows = true;
        let tokenizer = Tokenizer::new(TreeBuilder::new(sink, options()), TokenizerOpts::default());
        let input = BufferQueue::default();
        input.push_back(StrTendril::from_slice(html.strip_prefix('\u{feff}').unwrap_or(html)));
        Self { tokenizer, input }
    }

    /// Reads up to the next script's end and returns the script, or `None` at the end of the page.
    pub fn next_script(&self) -> Option<NodeId> {
        loop {
            match self.tokenizer.feed(&self.input) {
                TokenizerResult::Script(script) => {
                    self.tokenizer.sink.sink.release();
                    return Some(script);
                }
                TokenizerResult::EncodingIndicator(_) => {}
                TokenizerResult::Done => {
                    self.tokenizer.end();
                    self.tokenizer.sink.sink.release();
                    return None;
                }
            }
        }
    }

    /// Takes what a running script writes, before the rest of the page.
    pub fn write(&self, html: &str) {
        self.input.push_front(StrTendril::from_slice(html));
    }

    /// The fields, pictures and sheets read since the last call.
    pub fn take_marked(&self) -> Vec<NodeId> {
        self.tokenizer.sink.sink.marked.take()
    }

    pub fn is_quirky(&self) -> bool {
        self.tokenizer.sink.sink.quirks.get()
    }

    /// The line the script that `next_script` gave last starts on.
    pub fn script_line(&self) -> i32 {
        i32::try_from(self.tokenizer.sink.sink.script_line.get()).unwrap_or(1)
    }
}

/// A node outside of the document that holds others, as a script's `DocumentFragment` does.
pub fn fragment(mutator: &mut DocumentMutator) -> NodeId {
    let name = QualName::new(None, markup5ever::ns!(html), markup5ever::LocalName::from("#document-fragment"));
    mutator.create_element(name, Vec::new())
}

/// Reads `html` into the children of `parent`, as the content of `context`, or as a whole page when there is none.
pub fn into_fragment(document: &mut BaseDocument, parent: NodeId, context: Option<NodeId>, html: &str, makes_shadows: bool) {
    let holder = fragment(&mut document.mutate());
    let mut sink = Sink::new(document, holder);
    sink.makes_shadows = makes_shadows;
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    let builder = match context {
        Some(context) => TreeBuilder::new_for_fragment(sink, context, None, options()),
        None => TreeBuilder::new(sink, options()),
    };
    let mut tokens = TokenizerOpts::default();
    if context.is_some() {
        tokens.initial_state = Some(builder.tokenizer_state_for_context_elem(true));
    }
    let tokenizer = Tokenizer::new(builder, tokens);
    while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}
    tokenizer.end();
    tokenizer.sink.sink.release();
    drop(tokenizer);
    let mut mutator = document.mutate();
    // The content of a context stands in a root element of its own.
    let from = match context {
        Some(_) => mutator.last_child_id(holder),
        None => Some(holder),
    };
    if let Some(from) = from {
        let made = mutator.child_ids(from);
        drop(mutator);
        if blitz_dom::has_shadows() {
            for id in made {
                document.dom_insert(parent, id, None);
            }
        } else {
            document.mutate().append_children(parent, &made);
        }
        mutator = document.mutate();
    }
    mutator.remove_and_drop_node(holder);
}
