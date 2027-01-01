//! Shadow trees. Blitz's own tree, a node's `children` and `parent`, is the flat tree that a person sees: a host holds
//! what stands in its shadow tree, and a slot holds what is assigned to it. What scripts and selectors see, the DOM,
//! differs only around hosts and slots, and stands in each such node's `Aside`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use blitz_traits::node_id::NodeId;
use markup5ever::{LocalName, QualName, ns};
use style::author_styles::AuthorStyles;
use style::servo_arc::Arc;
use style::stylesheets::{DocumentStyleSheet, Origin};
use style::stylist::CascadeData;

use crate::node::{Node, NodeData};
use crate::{BaseDocument, DocumentMutator};

/// Where a node stands in the DOM, when that isn't where it stands in the flat tree.
#[derive(Default)]
pub struct Aside {
    /// The shadow root of a host.
    pub(crate) root: Option<NodeId>,
    /// The host of a shadow root.
    pub(crate) host: Option<NodeId>,
    /// The DOM children of a host, and those of a slot while others are assigned to it.
    pub(crate) light: Option<Vec<NodeId>>,
    /// The DOM parent of a node that stands elsewhere in the flat tree, or nowhere.
    pub(crate) parent: Option<NodeId>,
    /// The slot a node is assigned to.
    pub(crate) slot: Option<NodeId>,
    /// Whether scripts outside can't reach a shadow root.
    pub(crate) is_closed: bool,
    /// What the sheets of a shadow root say.
    pub(crate) styles: Option<Arc<CascadeData>>,
}

thread_local! {
    /// Whether any document of this thread has a shadow tree, as most have none.
    static ANY: Cell<bool> = const { Cell::new(false) };
    /// Whether selectors look through shadow trees, as a test's locators do.
    static PIERCES: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
pub struct Shadows {
    /// The roots whose sheets changed since their styles were worked out.
    changed: HashSet<NodeId>,
    roots: Vec<NodeId>,
    /// The sheets a script gave a root, by the element that holds each one's text.
    adopted: HashMap<NodeId, Vec<NodeId>>,
    /// The slots whose nodes changed since a script was last told.
    told: Vec<NodeId>,
}

pub(crate) fn start_anew() {
    ANY.set(false);
}

pub fn has_shadows() -> bool {
    ANY.get()
}

pub(crate) fn pierces() -> bool {
    PIERCES.get()
}

impl Node {
    fn aside(&self) -> Option<&Aside> {
        self.aside.as_deref()
    }

    /// The node's parent as scripts see it, which a shadow root has none of.
    pub fn dom_parent(&self) -> Option<NodeId> {
        self.aside().and_then(|aside| aside.parent).or(self.parent)
    }

    /// The node's children as scripts see them.
    pub fn dom_kids(&self) -> &[NodeId] {
        match self.aside() {
            Some(Aside { host: Some(host), .. }) => &self.with(*host).children,
            Some(Aside { light: Some(light), .. }) => light,
            _ => &self.children,
        }
    }

    pub fn shadow_root_id(&self) -> Option<NodeId> {
        self.aside()?.root
    }

    pub fn is_closed_root(&self) -> bool {
        self.aside().is_some_and(|aside| aside.is_closed)
    }

    pub fn shadow_host_id(&self) -> Option<NodeId> {
        self.aside()?.host
    }

    pub fn assigned_slot_id(&self) -> Option<NodeId> {
        self.aside()?.slot
    }

    pub(crate) fn shadow_styles(&self) -> Option<&Arc<CascadeData>> {
        self.aside()?.styles.as_ref()
    }

    /// The nodes that are assigned to this slot.
    pub fn assigned(&self) -> &[NodeId] {
        if self.aside().is_some_and(|aside| aside.light.is_some() && aside.root.is_none()) { &self.children } else { &[] }
    }

    /// The top of the DOM tree the node is in: the document, a shadow root, or what stands on its own.
    pub fn dom_top(&self) -> &Self {
        let mut at = self;
        while let Some(up) = at.dom_parent() {
            at = self.with(up);
        }
        at
    }

    /// The shadow root whose tree the node is in.
    pub fn containing_root(&self) -> Option<&Self> {
        if !has_shadows() {
            return None;
        }
        Some(self.dom_top()).filter(|top| top.shadow_host_id().is_some())
    }

    /// Whether the document holds the node, also within the shadow trees of its hosts.
    pub fn is_dom_connected(&self) -> bool {
        let mut at = self;
        loop {
            let top = at.dom_top();
            match top.shadow_host_id() {
                Some(host) => at = self.with(host),
                None => return matches!(top.data, NodeData::Document(_)),
            }
        }
    }

    /// The node's DOM sibling `by` places on.
    pub(crate) fn dom_beside(&self, by: isize) -> Option<&Self> {
        if !has_shadows() {
            return if by < 0 { self.backward(by.unsigned_abs()) } else { self.forward(by.unsigned_abs()) };
        }
        let siblings = self.with(self.dom_parent()?).dom_kids();
        let at = siblings.iter().position(|one| *one == self.id)?;
        siblings.get(at.checked_add_signed(by)?).map(|id| self.with(*id))
    }

    fn is_slot(&self) -> bool {
        self.element_data().is_some_and(|element| &*element.name.local == "slot" && element.name.ns == ns!(html))
    }

    fn plain(&self, name: &str) -> Option<&str> {
        self.element_data()?.attrs().iter().find(|one| &*one.name.local == name).map(|one| &*one.value)
    }

    pub(crate) fn parts(&self, attribute: &str) -> impl Iterator<Item = &str> {
        self.plain(attribute).unwrap_or_default().split_ascii_whitespace()
    }

    pub(crate) fn has_part(&self, name: &str) -> bool {
        self.parts("part").any(|one| one == name)
    }

    /// The names by which the host calls a part inside it outside.
    pub(crate) fn exported(&self, name: &str) -> Vec<String> {
        let all = self.plain("exportparts").unwrap_or_default().split(',');
        let named = all.map(|one| one.split_once(':').unwrap_or((one, one)));
        named.filter(|(inner, _)| inner.trim() == name).map(|(_, outer)| outer.trim().to_owned()).collect()
    }

    pub(crate) fn has_parts(&self) -> bool {
        has_shadows() && self.plain("part").is_some()
    }

    pub(crate) fn exports_parts(&self) -> bool {
        has_shadows() && self.plain("exportparts").is_some()
    }

    /// The name a part inside this host has, when `name` is what the host calls it outside.
    pub(crate) fn imported(&self, name: &str) -> Option<String> {
        self.plain("exportparts")?.split(',').find_map(|one| {
            let (inner, outer) = one.split_once(':').unwrap_or((one, one));
            (outer.trim() == name).then(|| inner.trim().to_owned())
        })
    }
}

impl BaseDocument {
    fn aside_of(&mut self, id: NodeId) -> &mut Aside {
        self.nodes[id].aside.get_or_insert_default()
    }

    /// Gives a host its shadow tree, which is empty yet.
    pub fn attach_shadow(&mut self, host: NodeId, is_closed: bool) -> NodeId {
        ANY.set(true);
        let name = QualName::new(None, ns!(html), LocalName::from("#document-fragment"));
        let root = self.mutate().create_element(name, Vec::new());
        let light = self.nodes[host].children.to_vec();
        for id in &light {
            self.mutate().remove_node(*id);
            self.aside_of(*id).parent = Some(host);
        }
        let aside = self.aside_of(root);
        aside.host = Some(host);
        aside.is_closed = is_closed;
        let aside = self.aside_of(host);
        aside.root = Some(root);
        aside.light = Some(light);
        self.shadows.roots.push(root);
        self.shadows.changed.insert(root);
        root
    }

    /// Puts a node where a script or the parser puts it in the DOM.
    pub fn dom_insert(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
        if !has_shadows() {
            match before {
                Some(before) => self.mutate().insert_nodes_before(before, &[child]),
                None => self.mutate().append_children(parent, &[child]),
            }
            return;
        }
        self.let_go(child);
        let host = self.nodes[parent].shadow_host_id();
        if let Some(host) = host {
            // A sheet that comes with it has to know its tree.
            self.aside_of(child).parent = Some(parent);
            match before {
                Some(before) => self.mutate().insert_nodes_before(before, &[child]),
                None => self.mutate().append_children(host, &[child]),
            }
        } else if self.nodes[parent].aside().is_some_and(|aside| aside.light.is_some()) {
            let light = self.aside_of(parent).light.get_or_insert_default();
            let at = before.and_then(|before| light.iter().position(|one| *one == before)).unwrap_or(light.len());
            light.insert(at, child);
            self.aside_of(child).parent = Some(parent);
        } else {
            match before {
                Some(before) => self.mutate().insert_nodes_before(before, &[child]),
                None => self.mutate().append_children(parent, &[child]),
            }
        }
        self.assign_around(parent, child);
    }

    /// Takes a node out of the DOM.
    pub fn dom_remove(&mut self, id: NodeId) {
        if !has_shadows() {
            return self.mutate().remove_node(id);
        }
        let parent = self.nodes[id].dom_parent();
        self.let_go(id);
        if let Some(parent) = parent {
            self.assign_around(parent, id);
        }
    }

    /// Takes a node out of both trees.
    fn let_go(&mut self, id: NodeId) {
        if self.nodes[id].parent.is_some() {
            self.mutate().remove_node(id);
        }
        let Some(aside) = self.nodes[id].aside.as_mut() else { return };
        let (parent, slot) = (aside.parent.take(), aside.slot.take());
        if let Some(light) = parent.and_then(|parent| self.nodes[parent].aside.as_mut()).and_then(|aside| aside.light.as_mut()) {
            light.retain(|one| *one != id);
        }
        self.shadows.told.extend(slot);
    }

    /// Assigns anew where `child` came to or went from `parent`.
    fn assign_around(&mut self, parent: NodeId, child: NodeId) {
        if let Some(root) = self.nodes[parent].shadow_root_id() {
            self.assign(root);
        }
        let root = self.nodes[parent].containing_root().map(|root| root.id);
        if let Some(root) = root
            && self.dom_elements(child, true).iter().any(|id| self.nodes[*id].is_slot())
        {
            self.assign(root);
        }
    }

    /// Assigns anew after an attribute changed.
    pub fn slot_changed(&mut self, id: NodeId) {
        if !has_shadows() {
            return;
        }
        let host = self.nodes[id].dom_parent().and_then(|parent| self.nodes[parent].shadow_root_id());
        let inside = self.nodes[id].is_slot().then(|| self.nodes[id].containing_root().map(|root| root.id)).flatten();
        for root in [host, inside].into_iter().flatten() {
            self.assign(root);
        }
    }

    /// The elements under a node in the order of the DOM, without those of other trees.
    pub fn dom_elements(&self, root: NodeId, itself: bool) -> Vec<NodeId> {
        let mut found = Vec::new();
        let mut rest: Vec<NodeId> = if itself { vec![root] } else { self.nodes[root].dom_kids().iter().rev().copied().collect() };
        while let Some(id) = rest.pop() {
            let node = &self.nodes[id];
            if node.is_element() {
                found.push(id);
                rest.extend(node.dom_kids().iter().rev().copied());
            }
        }
        found
    }

    /// Every element under a node that a person could see, in the order they see them, also within shadow trees.
    pub fn flat_elements(&self, root: NodeId) -> Vec<NodeId> {
        let mut found = Vec::new();
        let mut rest: Vec<NodeId> = self.nodes[root].children.iter().rev().copied().collect();
        while let Some(id) = rest.pop() {
            let node = &self.nodes[id];
            if node.is_element() {
                found.push(id);
                rest.extend(node.children.iter().rev().copied());
            }
        }
        found
    }

    /// Every element under a node that fits the selector, whose parts may stand on two sides of a host.
    pub fn query_piercing(&self, root: NodeId, selector: &str) -> Result<Vec<NodeId>, String> {
        let mut all = self.flat_elements(root);
        let list = self.try_parse_selector_list(selector).map_err(|_| format!("`{selector}` is no CSS selector"))?;
        self.piercing(|document| all.retain(|id| document.nodes[*id].matches_selector_raw(&list)));
        Ok(all)
    }

    /// Puts each child of the host where its slot is in the shadow tree.
    fn assign(&mut self, root: NodeId) {
        let Some(host) = self.nodes[root].shadow_host_id() else { return };
        let light = self.nodes[host].aside().and_then(|aside| aside.light.clone()).unwrap_or_default();
        let slots: Vec<NodeId> = self.dom_elements(root, false).into_iter().filter(|id| self.nodes[*id].is_slot()).collect();
        let mut named: HashMap<String, NodeId> = HashMap::new();
        for slot in &slots {
            named.entry(self.nodes[*slot].plain("name").unwrap_or_default().to_owned()).or_insert(*slot);
        }
        let mut wanted: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for id in light {
            let node = &self.nodes[id];
            if !matches!(node.data, NodeData::Element(_) | NodeData::Text(_)) {
                continue;
            }
            let slot = named.get(node.plain("slot").unwrap_or_default()).copied();
            match slot {
                Some(slot) => wanted.entry(slot).or_default().push(id),
                None => {
                    if let Some(old) = self.aside_of(id).slot.take() {
                        self.mutate().remove_node(id);
                        self.shadows.told.push(old);
                    }
                }
            }
        }
        // Each node leaves the slot it no longer belongs to before one comes to it.
        for slot in &slots {
            let now = wanted.get(slot).cloned().unwrap_or_default();
            let is_taken = self.nodes[*slot].aside().is_some_and(|aside| aside.light.is_some());
            // The last of them may be gone already, and then the slot shows its own content again.
            if self.nodes[*slot].assigned() == now.as_slice() && is_taken != now.is_empty() {
                continue;
            }
            self.shadows.told.push(*slot);
            if !is_taken {
                let own = self.nodes[*slot].children.to_vec();
                for id in &own {
                    self.mutate().remove_node(*id);
                    self.aside_of(*id).parent = Some(*slot);
                }
                self.aside_of(*slot).light = Some(own);
            }
            for old in self.nodes[*slot].children.to_vec() {
                self.mutate().remove_node(old);
                let aside = self.aside_of(old);
                if aside.slot == Some(*slot) {
                    aside.slot = None;
                }
            }
            if now.is_empty() {
                let own = self.aside_of(*slot).light.take().unwrap_or_default();
                for id in &own {
                    self.aside_of(*id).parent = None;
                }
                self.mutate().append_children(*slot, &own);
            } else {
                for id in &now {
                    self.aside_of(*id).slot = Some(*slot);
                }
                self.mutate().append_children(*slot, &now);
            }
        }
    }

    /// The slots whose nodes changed since the last call.
    pub fn take_changed_slots(&mut self) -> Vec<NodeId> {
        let mut told = std::mem::take(&mut self.shadows.told);
        let mut seen = HashSet::new();
        told.retain(|slot| seen.insert(*slot) && self.nodes.get(*slot).is_some());
        told
    }

    // ---- Styles

    /// Styles anew the shadow tree around an element whose attribute changed, as what is in a slot or a part follows it.
    pub fn shadow_around_changed(&mut self, id: NodeId) {
        let node = &self.nodes[id];
        let host = node.containing_root().and_then(Node::shadow_host_id).or_else(|| node.shadow_root_id().map(|_| id));
        if let Some(host) = host {
            self.hold_restyle(host);
        }
    }

    /// Whether a sheet of this element styles a shadow tree, which then is styled anew.
    pub(crate) fn styles_shadow(&mut self, id: NodeId) -> bool {
        let root = self.nodes[id].containing_root().map(|root| root.id);
        if let Some(root) = root {
            self.shadows.changed.insert(root);
        }
        root.is_some()
    }

    /// Styles anew each shadow tree a sheet is in.
    pub fn sheet_changed(&mut self, id: NodeId) {
        if !has_shadows() {
            return;
        }
        self.stylist.forget_author_data();
        self.styles_shadow(id);
        let users = self.shadows.adopted.iter().filter(|(_, sheets)| sheets.contains(&id)).map(|(root, _)| *root);
        self.shadows.changed.extend(users.collect::<Vec<_>>());
    }

    /// Styles every shadow tree anew, as when a media query may have another answer.
    pub fn shadows_changed(&mut self) {
        self.shadows.changed.extend(self.shadows.roots.iter().copied());
    }

    /// Gives a shadow root or the document the sheets a script made, each by the `<style>` that holds its text.
    pub fn adopt_sheets(&mut self, root: NodeId, sheets: Vec<NodeId>) {
        for id in &sheets {
            if !self.nodes_to_stylesheet.contains_key(id) {
                self.make_apart(*id);
            }
        }
        let is_document = self.nodes[root].shadow_host_id().is_none();
        if is_document {
            let guard = self.guard.clone();
            let old = self.shadows.adopted.get(&root).cloned().unwrap_or_default();
            for id in old {
                self.stylist.remove_stylesheet(self.nodes_to_stylesheet[&id].clone(), &guard.read());
            }
            // They come after every sheet of the page.
            for id in &sheets {
                self.stylist.append_stylesheet(self.nodes_to_stylesheet[id].clone(), &guard.read());
            }
            self.stylist.force_stylesheet_origins_dirty(Origin::Author.into());
            self.stylesheet_generation += 1;
        } else {
            self.shadows.changed.insert(root);
        }
        self.shadows.adopted.insert(root, sheets);
    }

    /// Reads a sheet that stands in no tree.
    pub fn make_apart(&mut self, id: NodeId) {
        let text = self.nodes[id].text_content();
        let sheet = self.make_stylesheet(text, Origin::Author);
        let old = self.nodes_to_stylesheet.insert(id, sheet.clone());
        self.stylesheet_generation += 1;
        let document = self.root_node_id;
        if let Some(old) = old
            && self.shadows.adopted.get(&document).is_some_and(|all| all.contains(&id))
        {
            let guard = self.guard.clone();
            self.stylist.insert_stylesheet_before(sheet, old.clone(), &guard.read());
            self.stylist.remove_stylesheet(old, &guard.read());
            self.stylist.force_stylesheet_origins_dirty(Origin::Author.into());
        }
        self.sheet_changed(id);
    }

    pub(crate) fn is_adopted(&self, root: NodeId, id: NodeId) -> bool {
        self.shadows.adopted.get(&root).is_some_and(|all| all.contains(&id))
    }

    /// Where a sheet stands among those of the document, after which come those a script gave it. A sheet of a shadow
    /// tree has no place.
    pub(crate) fn sheet_place(&self, id: NodeId) -> Option<Vec<usize>> {
        if let Some(at) = self.shadows.adopted.get(&self.root_node_id).and_then(|all| all.iter().position(|one| *one == id)) {
            return Some(vec![usize::MAX, at]);
        }
        let in_document = self.nodes[id].flags.is_in_document() && (!has_shadows() || self.nodes[id].containing_root().is_none());
        in_document.then(|| self.tree_place(id))
    }

    /// Works out what the sheets of each changed shadow tree say, before the page is styled.
    pub(crate) fn flush_shadow_styles(&mut self) {
        if self.shadows.changed.is_empty() {
            return;
        }
        for root in std::mem::take(&mut self.shadows.changed) {
            let Some(host) = self.nodes.get(root).and_then(Node::shadow_host_id) else { continue };
            let mut sheets: Vec<DocumentStyleSheet> = Vec::new();
            let own = self.dom_elements(root, false);
            let adopted = self.shadows.adopted.get(&root).into_iter().flatten().copied();
            sheets.extend(own.into_iter().chain(adopted).filter_map(|id| self.nodes_to_stylesheet.get(&id).cloned()));
            let guard = self.guard.clone();
            let guard = guard.read();
            let mut styles = AuthorStyles::<DocumentStyleSheet>::new();
            for sheet in sheets {
                styles.stylesheets.append_stylesheet(sheet, &guard);
            }
            styles.flush(&mut self.stylist, &guard);
            self.aside_of(root).styles = Some(styles.data.clone());
            self.hold_restyle(host);
        }
    }

    /// Runs `run` with selectors that look through shadow trees.
    pub fn piercing<T>(&self, run: impl FnOnce(&Self) -> T) -> T {
        PIERCES.set(true);
        let done = run(self);
        PIERCES.set(false);
        done
    }
}

impl DocumentMutator<'_> {
    pub fn attach_shadow(&mut self, host: NodeId, is_closed: bool) -> NodeId {
        self.doc.attach_shadow(host, is_closed)
    }

    /// Adds a node where the parser puts it, also in a host that has its shadow tree already.
    pub fn dom_append(&mut self, parent: NodeId, child: NodeId) {
        if self.doc.nodes[parent].aside().is_some() {
            self.doc.dom_insert(parent, child, None);
        } else {
            self.append_children(parent, &[child]);
        }
    }
}
