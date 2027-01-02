//! What PHP#'s browser engine holds of a document beside Blitz: states that its own scripts and input set, with no event
//! of Blitz's.

use stylo_taffy::CopyStyleGetters;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use blitz_traits::node_id::NodeId;
use markup5ever::local_name;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::stylist::Stylist;
use style::values::computed::Contain;
use style::values::specified::ContainerType;
use style::animation::{AnimationState, KeyframesIterationState};
use selectors::matching::ElementSelectorFlags;
use style_dom::ElementState;

use crate::document::BoundingRect;
use crate::{NodeData, BaseDocument, Document};
use crate::layout::{LayoutPassState, controls, resolve_calc_value};
use crate::node::{Node, NodeFlags, TextBrush};

/// Widths of texts by the text, the font's families, its size and its weight.
type Widths = HashMap<(String, String, u32, u32), f32>;

#[derive(Default)]
pub struct Held {
    /// What selects show.
    pub(crate) texts: HashMap<NodeId, String>,
    pub(crate) widths: Widths,
    /// What fields read from fonts, by the font's families, its weight and whether it leans.
    pub(crate) fonts: HashMap<(String, u32, bool), crate::layout::controls::FieldFont>,
    /// Whether a box says its least or its most width by its content.
    pub(crate) has_limits: bool,
    /// What selects and buttons show, shaped for a picture.
    labels: HashMap<NodeId, parley::Layout<TextBrush>>,
    rows: HashMap<NodeId, Vec<(parley::Layout<TextBrush>, bool)>>,
    /// The text of the button that a file field has.
    file_buttons: HashMap<NodeId, parley::Layout<TextBrush>>,
    /// The size each query container had when its content was styled.
    containers: HashMap<NodeId, (f32, f32)>,
    looked_for: Option<LookedFor>,
    /// The tops of trees that load nothing, as what stands in a template.
    still: HashSet<NodeId>,
    /// Whether something changed since the last style that a `:has()` looks for.
    is_changed_inside: bool,
    /// What stands in the top layer, the lowest first, each with its box of `::backdrop`.
    pub(crate) tops: Vec<(NodeId, Option<NodeId>)>,
}

/// What the `:has()` of the sheets of one generation look for.
struct LookedFor {
    generation: u64,
    is_used: bool,
    classes: HashSet<String>,
    ids: HashSet<String>,
    attributes: HashSet<String>,
    types: HashSet<String>,
    /// Whether one looks for an element of any kind, or for its place.
    looks_for_any: bool,
    looks_for_state: bool,
}

impl LookedFor {
    fn of(stylist: &Stylist, generation: u64) -> Self {
        let mut found = Self {
            generation,
            is_used: false,
            classes: HashSet::new(),
            ids: HashSet::new(),
            attributes: HashSet::new(),
            types: HashSet::new(),
            looks_for_any: false,
            looks_for_state: false,
        };
        for (data, _) in stylist.iter_origins() {
            let (map, more) = (data.relative_selector_invalidation_map(), data.relative_invalidation_map_attributes());
            found.is_used |= more.used;
            found.classes.extend(map.class_to_selector.iter().map(|(name, _)| name.to_string()));
            found.ids.extend(map.id_to_selector.iter().map(|(name, _)| name.to_string()));
            found.attributes.extend(map.other_attribute_affecting_selectors.iter().map(|(name, _)| name.to_string()));
            found.types.extend(more.type_to_selector.iter().map(|(name, _)| name.to_string()));
            found.looks_for_any |= !more.any_to_selector.is_empty() || more.ts_state_to_selector.len() > 0;
            found.looks_for_state |= map.state_affecting_selectors.len() > 0;
        }
        found
    }
}

impl BaseDocument {
    /// Gives every element a new look when something changed that a `:has()` looks for.
    pub fn hold_look_inside(&mut self) {
        let is_known = self.held.looked_for.as_ref().is_some_and(|looked| looked.generation == self.stylesheet_generation);
        if !is_known {
            self.held.looked_for = Some(LookedFor::of(&self.stylist, self.stylesheet_generation));
            self.held.is_changed_inside = true;
        }
        let looks = self.held.looked_for.as_ref().is_some_and(|looked| looked.is_used);
        if std::mem::take(&mut self.held.is_changed_inside)
            && looks
            && let Some(root) = self.try_root_element().map(|root| root.id)
        {
            self.nodes[root].set_restyle_hint(RestyleHint::restyle_subtree());
        }
    }

    /// What of an element a `:has()` looks for, which differs once a change of the element matters to one.
    pub fn looked_for(&self, node_id: NodeId) -> Vec<String> {
        let (Some(looked), Some(node)) = (&self.held.looked_for, self.get_node(node_id)) else { return Vec::new() };
        let Some(element) = node.element_data().filter(|_| looked.is_used) else { return Vec::new() };
        let mut found = Vec::new();
        for attribute in element.attrs().iter() {
            let (name, value) = (&*attribute.name.local, &*attribute.value);
            match name {
                "class" => found.extend(value.split_ascii_whitespace().filter(|one| looked.classes.contains(*one)).map(str::to_owned)),
                "id" if looked.ids.contains(value) => found.push(value.to_owned()),
                _ => {}
            }
            if looked.attributes.contains(name) {
                found.push(format!("{name}={value}"));
            }
        }
        found
    }

    /// Takes note that anything may have changed that a `:has()` looks for.
    pub fn is_changed_inside(&mut self) {
        self.held.is_changed_inside = true;
    }

    /// Styles anew what a `:has()` decides the look of, once something of `node_id` changed that one may look for. While
    /// it matched, the style engine marked each element whose content or later siblings it looked through.
    pub fn changes_inside(&mut self, node_id: NodeId) {
        if self.held.is_changed_inside {
            return;
        }
        let of = |id: NodeId| {
            let node = &self.nodes[id];
            if node.is_element() { node.selector_flags().get() } else { ElementSelectorFlags::empty() }
        };
        let (mut alone, mut with_rest) = (Vec::new(), Vec::new());
        let mut check = |id: NodeId| {
            if of(id).contains(ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR_NON_SUBJECT) {
                with_rest.push(id);
            } else if of(id).contains(ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR) {
                alone.push(id);
            }
        };
        let mut up = Some(node_id);
        while let Some(id) = up {
            check(id);
            let parent = self.nodes[id].parent;
            let siblings = parent.map(|parent| self.nodes[parent].children.as_slice()).unwrap_or_default();
            let place = siblings.iter().position(|one| *one == id).unwrap_or(0);
            let searched = siblings[..place].iter().rev().filter(|one| self.nodes[**one].is_element());
            for sibling in searched {
                if !of(*sibling).contains(ElementSelectorFlags::RELATIVE_SELECTOR_SEARCH_DIRECTION_SIBLING) {
                    break;
                }
                check(*sibling);
            }
            up = parent;
        }
        for id in alone {
            self.nodes[id].set_restyle_hint(RestyleHint::RESTYLE_SELF);
            self.nodes[id].mark_ancestors_dirty();
        }
        for id in with_rest {
            let siblings = self.nodes[id].parent.map(|parent| self.nodes[parent].children.to_vec()).unwrap_or_default();
            let place = siblings.iter().position(|one| *one == id).unwrap_or(siblings.len());
            for one in std::iter::once(id).chain(siblings.into_iter().skip(place + 1)) {
                if self.nodes[one].is_element() {
                    self.hold_restyle(one);
                }
            }
        }
    }

    /// Takes note of a part of the tree that comes or goes.
    pub fn moves_inside(&mut self, node_id: NodeId) {
        let Some(looked) = self.held.looked_for.as_ref().filter(|looked| looked.is_used) else { return };
        let (mut left, mut matters) = (vec![node_id], looked.looks_for_any);
        while let Some(id) = left.pop().filter(|_| !matters) {
            let Some(node) = self.get_node(id) else { continue };
            let name = node.element_data().map(|element| &*element.name.local);
            matters = name.is_some_and(|name| looked.types.contains(name)) || !self.looked_for(id).is_empty();
            left.extend(node.children.iter().copied());
        }
        if matters {
            self.changes_inside(node_id);
        }
    }

    /// Styles the content of each query container anew whose size changed, and says whether there was one.
    pub fn hold_containers(&mut self) -> bool {
        let mut changed = Vec::new();
        for (id, node) in self.nodes.iter() {
            let is_container = node.flags.is_in_document()
                && node.is_element()
                && node.primary_styles().is_some_and(|styles| *styles.get_box().get_container_type() != ContainerType::NORMAL);
            if !is_container {
                continue;
            }
            let size = content_size(node);
            if self.held.containers.get(&id) != Some(&size) {
                changed.push((id, size));
            }
        }
        for (id, size) in &changed {
            self.held.containers.insert(*id, *size);
            self.nodes[*id].set_restyle_hint(RestyleHint::restyle_subtree());
            self.nodes[*id].mark_ancestors_dirty();
        }
        !changed.is_empty()
    }

    /// Shapes what each select and button shows, before a picture is made.
    pub fn hold_labels(&mut self) {
        let controls: Vec<NodeId> = self.nodes.iter().filter(|(_, node)| node.flags.is_in_document()).map(|(id, _)| id).collect();
        self.held.labels.clear();
        self.held.rows.clear();
        self.held.file_buttons.clear();
        for id in controls {
            let rows = controls::rows(self, id);
            if !rows.is_empty() {
                let rows = rows.into_iter().map(|(text, is_chosen)| (controls::shaped(self, id, &text), is_chosen)).collect();
                self.held.rows.insert(id, rows);
                continue;
            }
            if self.nodes[id].element_data().is_some_and(|element| element.attr(local_name!("type")) == Some("file")) {
                let many = self.nodes[id].attr(local_name!("multiple")).is_some();
                let button = controls::shaped(self, id, if many { "Choose Files" } else { "Choose File" });
                self.held.file_buttons.insert(id, button);
            }
            if let Some(text) = controls::label(self, id).or_else(|| controls::placeholder(self, id)).filter(|text| !text.is_empty()) {
                let layout = controls::shaped(self, id, &text);
                self.held.labels.insert(id, layout);
            }
        }
    }

    /// The value a script or a visitor gave a control that holds no text of its own.
    /// Shows another document in an iframe, or none. The browser lays that one out itself.
    pub fn hold_document(&mut self, node_id: NodeId, shown: Option<Box<dyn Document>>) {
        let Some(element) = self.nodes.get_mut(node_id).and_then(Node::element_data_mut) else { return };
        match shown {
            Some(shown) => element.set_sub_document(shown),
            None => element.remove_sub_document(),
        }
    }

    pub fn held_text(&self, node_id: NodeId) -> Option<&str> {
        self.held.texts.get(&node_id).map(String::as_str)
    }

    /// What the button of a file field says.
    pub fn held_button(&self, node_id: NodeId) -> Option<&parley::Layout<TextBrush>> {
        self.held.file_buttons.get(&node_id)
    }

    /// The rows of a list, whether each is chosen, and how high one is.
    pub fn held_rows(&self, node_id: NodeId) -> Option<(&[(parley::Layout<TextBrush>, bool)], f32)> {
        let size = self.nodes[node_id].primary_styles()?.get_font().font_size.used_size().px();
        Some((self.held.rows.get(&node_id)?, controls::row_height(size)))
    }

    pub fn held_label(&self, node_id: NodeId) -> Option<&parley::Layout<TextBrush>> {
        self.held.labels.get(&node_id)
    }

    /// The source of an inline `<svg>`, with each symbol of another one that it uses, as an icon sheet's.
    pub(crate) fn svg_with_what_it_uses(&self, node_id: NodeId) -> String {
        let mut source = self.nodes[node_id].svg_source();
        let (mut used, mut looked_in) = (vec![node_id], 0);
        while let Some(&one) = used.get(looked_in) {
            looked_in += 1;
            let mut inside = vec![one];
            while let Some(id) = inside.pop() {
                let node = &self.nodes[id];
                inside.extend(&node.children);
                let Some(element) = node.element_data().filter(|element| &*element.name.local == "use") else { continue };
                let href = element.attrs().iter().find(|attribute| &*attribute.name.local == "href");
                let wanted = href.and_then(|href| href.value.strip_prefix('#')).and_then(|name| self.get_element_by_id(name));
                let Some(wanted) = wanted.filter(|wanted| !used.contains(wanted) && used.len() < 64) else { continue };
                let mut above = Some(wanted);
                while let Some(id) = above.filter(|id| *id != node_id) {
                    above = self.nodes[id].parent;
                }
                if above.is_none() {
                    used.push(wanted);
                }
            }
        }
        if used.len() > 1
            && let Some(end) = source.rfind("</svg>")
        {
            let symbols: String = used[1..].iter().map(|id| self.nodes[*id].svg_source()).collect();
            source.insert_str(end, &format!("<defs>{symbols}</defs>"));
        }
        source
    }

    /// Turns a state of an element on or off, and says whether a style depends on it.
    pub fn hold_state(&mut self, node_id: NodeId, state: ElementState, on: bool) -> bool {
        let Some(node) = self.nodes.get(node_id) else { return false };
        if node.element_data().is_none() || node.element_state().contains(state) == on {
            return false;
        }
        let in_document = node.flags.contains(NodeFlags::IS_IN_DOCUMENT);
        if self.held.looked_for.as_ref().is_some_and(|looked| looked.looks_for_state) {
            self.changes_inside(node_id);
        }
        let styled = in_document && self.style_depends_on_state(state);
        if styled {
            self.snapshot_node_state_only(node_id);
            self.nodes[node_id].mark_ancestors_dirty();
        }
        self.nodes[node_id].element_state_mut().set(state, on);

        styled
    }

    /// Styles everything in an element anew, as after a change that its content's own state doesn't show.
    pub fn hold_restyle(&mut self, node_id: NodeId) {
        self.nodes[node_id].set_restyle_hint(RestyleHint::restyle_subtree());
        self.nodes[node_id].mark_ancestors_dirty();
    }

    /// Moves the focus, with a ring when the keyboard moved it, and says whether a style depends on it.
    pub fn hold_focus(&mut self, node_id: Option<NodeId>, ring: bool) -> bool {
        let mut styled = false;
        for id in self.maybe_node_element_ancestors(self.focus_node_id) {
            styled |= self.hold_state(id, ElementState::FOCUS, false);
            styled |= self.hold_state(id, ElementState::FOCUSRING, false);
            styled |= self.hold_state(id, ElementState::FOCUS_WITHIN, false);
        }
        self.focus_node_id = node_id;
        if let Some(id) = node_id {
            styled |= self.hold_state(id, ElementState::FOCUS, true);
            styled |= ring && self.hold_state(id, ElementState::FOCUSRING, true);
            for up in self.node_element_ancestors(id) {
                styled |= self.hold_state(up, ElementState::FOCUS_WITHIN, true);
            }
        }

        styled
    }

    /// The element with the focus, when one has it.
    pub fn held_focus(&self) -> Option<NodeId> {
        self.focus_node_id
    }

    /// Marks the element a button is held on, with each one that holds it.
    pub fn hold_active(&mut self, node_id: Option<NodeId>) -> bool {
        let mut styled = false;
        for id in self.maybe_node_element_ancestors(self.active_node_id) {
            styled |= self.hold_state(id, ElementState::ACTIVE, false);
        }
        self.active_node_id = node_id;
        for id in self.maybe_node_element_ancestors(node_id) {
            styled |= self.hold_state(id, ElementState::ACTIVE, true);
        }

        styled
    }

    /// Whether a style asks which fields hold what they should, as `:invalid` does.
    pub fn asks_for_validity(&self) -> bool {
        let asked = ElementState::VALID | ElementState::INVALID | ElementState::USER_VALID | ElementState::USER_INVALID | ElementState::INRANGE | ElementState::OUTOFRANGE | ElementState::DEFAULT;
        self.stylist.iter_origins().any(|(data, _)| data.has_state_dependency(asked))
    }

    /// When a transition, or an animation that has an end, next starts, turns or ends after `now`, in seconds of the
    /// document's time. `None` when nothing is on its way to an end.
    pub fn next_turn(&self, now: f64) -> Option<f64> {
        let under_way = |state: &AnimationState| matches!(state, AnimationState::Pending | AnimationState::Running);
        let sets = self.animations.sets.read();
        let transitions = sets.values().flat_map(|set| &set.transitions).filter(|one| under_way(&one.state));
        let animations = sets.values().flat_map(|set| &set.animations).filter(|one| {
            under_way(&one.state) && !matches!(one.iteration_state, KeyframesIterationState::Infinite(_))
        });
        let spans = transitions
            .map(|one| (one.start_time, one.property_animation.duration))
            .chain(animations.map(|one| (one.started_at, one.current_iteration_duration())));
        spans.map(|(start, lasts)| if start > now { start } else { (start + lasts).max(now) }).min_by(f64::total_cmp)
    }

    /// Shows a text in a field, in place of what its attribute says.
    pub fn hold_text(&mut self, node_id: NodeId, text: &str) {
        let is_sized_by_text = |node: &Node| node.primary_styles().is_some_and(|styles| styles.get_ui().field_sizing == style::values::computed::FieldSizing::Content);
        if let Some(node) = self.nodes.get_mut(node_id).filter(|node| is_sized_by_text(node)) {
            node.insert_damage(crate::layout::damage::ONLY_RELAYOUT);
            node.mark_damaged();
        }
        let Some(element) = self.nodes.get_mut(node_id).and_then(|node| node.element_data_mut()) else { return };
        if &*element.name.local == "select" {
            self.held.texts.insert(node_id, text.to_owned());
            return;
        }
        if let Some(input) = element.text_input_data_mut()
            && input.editor.raw_text() != text
        {
            let mut fonts = self.font_ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            input.set_text(&mut fonts, &mut self.layout_ctx, text);
        } else if element.text_input_data().is_none() {
            self.held.texts.insert(node_id, text.to_owned());
        }
    }

    /// The width and height of the picture an `<img>` holds, once it came.
    pub fn picture_size(&self, node_id: NodeId) -> Option<(f32, f32)> {
        let element = self.nodes.get(node_id)?.element_data()?;
        if let Some(raster) = element.raster_image_data() {
            return Some((raster.width as f32, raster.height as f32));
        }
        element.svg_data().map(|tree| (tree.size().width(), tree.size().height()))
    }

    /// Where a node stands in the tree, which orders nodes as the page does.
    pub fn tree_place(&self, node_id: NodeId) -> Vec<usize> {
        let mut place = Vec::new();
        let mut at = node_id;
        while let Some(parent) = self.nodes.get(at).and_then(|node| node.parent) {
            let siblings = &self.nodes[parent].children;
            place.push(siblings.iter().position(|one| *one == at).unwrap_or(usize::MAX));
            at = parent;
        }
        place.reverse();
        place
    }

    /// Whether the media query matches the page as it is now.
    pub fn matches_media(&mut self, query: &str) -> bool {
        self.media_matches(query)
    }
}

/// The size of an element's content, which container queries ask for.
pub(crate) fn content_size(node: &Node) -> (f32, f32) {
    let layout = node.unrounded_layout();
    let (border, padding) = (layout.border, layout.padding);
    let width = layout.size.width - border.left - border.right - padding.left - padding.right;
    let height = layout.size.height - border.top - border.bottom - padding.top - padding.bottom;
    (width.max(0.0), height.max(0.0))
}

/// Whether an element's language, which the nearest `lang` around it names, is this one or a kind of it.
pub(crate) fn speaks(node: &Node, asked: &str) -> bool {
    let mut up = Some(node);
    while let Some(one) = up {
        if let Some(own) = one.element_data().and_then(|element| element.attr(local_name!("lang"))) {
            let same = own.get(..asked.len()).is_some_and(|start| start.eq_ignore_ascii_case(asked));
            return same && !asked.is_empty() && matches!(own.as_bytes().get(asked.len()), None | Some(b'-'));
        }
        up = one.parent.or_else(|| one.shadow_host_id()).map(|id| one.with(id));
    }
    false
}

/// Whether nothing but the padding or the border of an element stands after this text on its line. The space that the
/// text ends with is not shown then, as at the end of any line.
pub(crate) fn ends_its_line(text: &Node) -> bool {
    use style::properties::longhands::white_space_collapse::computed_value::T as WhiteSpaceCollapse;
    let (mut at, mut has_edge) = (text, false);
    loop {
        let Some(up) = at.parent.map(|id| at.with(id)) else { return false };
        for id in up.children.iter().rev().take_while(|id| **id != at.id) {
            let next = at.with(*id);
            match &next.data {
                NodeData::Text(text) if text.content.trim_ascii().is_empty() => {}
                NodeData::Comment { .. } => {}
                _ => return false,
            }
        }
        let is_collapsed = up.primary_styles().is_some_and(|styles| styles.get_inherited_text().white_space_collapse == WhiteSpaceCollapse::Collapse);
        if !is_collapsed || up.after().is_some() || !up.places.is_empty() {
            return false;
        }
        if !up.is_non_atomic_inline() {
            return has_edge;
        }
        has_edge |= edges(up).1 != 0.0;
        at = up;
    }
}

/// How far `position: relative` moves what stands in a line, by itself and by the elements around it up to the box of the
/// lines.
pub(crate) fn line_shift(node: &Node, root: &Node) -> (f32, f32) {
    use style::values::generics::position::GenericInset;
    let (mut x, mut y) = (0.0, 0.0);
    let mut at = Some(node);
    while let Some(one) = at.filter(|one| one.id != root.id) {
        if one.is_non_atomic_inline()
            && let Some(styles) = one.primary_styles()
            && styles.get_box().position == style::values::computed::PositionProperty::Relative
        {
            let inside = root.unrounded_layout();
            let room = inside.size - (inside.padding + inside.border).sum_axes();
            let side = |inset: &style::values::computed::Inset, room: f32| match inset {
                GenericInset::LengthPercentage(length) => Some(length.resolve(style::values::computed::Length::new(room)).px()),
                _ => None,
            };
            let inset = styles.get_position();
            x += side(&inset.left, room.width).or_else(|| side(&inset.right, room.width).map(|right| -right)).unwrap_or(0.0);
            y += side(&inset.top, room.height).or_else(|| side(&inset.bottom, room.height).map(|bottom| -bottom)).unwrap_or(0.0);
        }
        at = one.parent.map(|id| one.with(id));
    }
    (x, y)
}

impl BaseDocument {
    /// How far `position: relative` moves the letters of a node from their place in the lines of `root`.
    pub fn line_shift(&self, node: NodeId, root: NodeId) -> kurbo::Vec2 {
        let (Some(node), Some(root)) = (self.get_node(node), self.get_node(root)) else { return kurbo::Vec2::ZERO };
        let (x, y) = line_shift(node, root);
        kurbo::Vec2::new(f64::from(x), f64::from(y))
    }
}

/// How far the text in the place of a picture starts to the right, where the sign of a lost picture stands.
pub(crate) fn sign_room(node: &Node) -> f32 {
    if node.lost_image_text().is_some_and(|text| !text.is_empty()) { 16.0 } else { 0.0 }
}

/// Whether this box has a line also when nothing stands in it.
pub(crate) fn has_own_line(node: &Node) -> bool {
    is_editing_host(node) || !node.places.is_empty() || node.is_lost_with_shape() || node.lost_image_text().is_some_and(|text| !text.is_empty())
}

/// Whether a person edits this box as a whole. It has a line to write in, also when nothing stands in it yet.
fn is_editing_host(node: &Node) -> bool {
    let is_editable = |node: &Node| {
        node.element_data()?.attrs().iter().find(|one| &*one.name.local == "contenteditable").map(|one| !one.value.eq_ignore_ascii_case("false"))
    };
    if is_editable(node) != Some(true) {
        return false;
    }
    let mut up = node.parent;
    while let Some(holder) = up.map(|id| node.with(id)) {
        match is_editable(holder) {
            Some(is) => return !is,
            None => up = holder.parent,
        }
    }
    true
}

/// Whether a control is off because a fieldset around it is. What stands in the fieldset's first legend stays on.
pub fn is_in_disabled_fieldset(node: &Node) -> bool {
    let is_control = node.element_data().is_some_and(|element| {
        matches!(&*element.name.local, "button" | "input" | "select" | "textarea" | "fieldset")
    });
    let (mut child, mut up) = (node.id, node.parent.filter(|_| is_control));
    while let Some(holder) = up.map(|id| node.with(id)) {
        let is_named = |id: NodeId, name: &str| node.with(id).element_data().is_some_and(|element| &*element.name.local == name);
        if is_named(holder.id, "fieldset") && holder.attr(local_name!("disabled")).is_some() {
            let legend = holder.children.iter().copied().find(|one| is_named(*one, "legend"));
            if legend != Some(child) {
                return true;
            }
        }
        (child, up) = (holder.id, holder.parent);
    }
    false
}

thread_local! {
    /// The parts of a family that each have only some characters, by the family's name. A page's fonts belong to the one
    /// page its thread has.
    static SUBSETS: RefCell<HashMap<String, Vec<Vec<RangeInclusive<u32>>>>> = RefCell::default();
}

pub(crate) fn forget_subsets() {
    SUBSETS.take();
    FONTS.take();
    SUBSETS.take();
}

thread_local! {
    static FONTS: RefCell<Fonts> = RefCell::default();
}

/// The fonts a page names and doesn't have yet, and what its text asks for. A font loads once text needs it.
#[derive(Default)]
struct Fonts {
    waiting: Vec<WaitingFont>,
    families: HashSet<String>,
    letters: HashSet<u32>,
    /// The letters below 128, one bit each.
    plain: u128,
}

struct WaitingFont {
    family: String,
    ranges: Option<Vec<RangeInclusive<u32>>>,
    load: Box<dyn FnOnce()>,
}

impl Fonts {
    fn has_any_of(&self, ranges: &[RangeInclusive<u32>]) -> bool {
        let plain = |range: &RangeInclusive<u32>| (*range.start()..=(*range.end()).min(127)).any(|one| self.plain >> one & 1 == 1);
        ranges.iter().any(|range| plain(range) || self.letters.iter().any(|one| range.contains(one)))
    }
}

pub(crate) fn wait_for_font(family: &str, ranges: Option<Vec<RangeInclusive<u32>>>, load: impl FnOnce() + 'static) {
    let font = WaitingFont { family: family.to_lowercase(), ranges, load: Box::new(load) };
    FONTS.with_borrow_mut(|fonts| fonts.waiting.push(font));
}

/// Takes note of text that is laid out.
pub(crate) fn lays_out(text: &str) {
    FONTS.with_borrow_mut(|fonts| {
        for letter in text.chars().map(u32::from) {
            if letter < 128 {
                fonts.plain |= 1 << letter;
            } else {
                fonts.letters.insert(letter);
            }
        }
    });
}

/// Forgets what the pages of another visitor left on this thread.
pub fn start_anew() {
    forget_subsets();
    crate::shadow::start_anew();
}

/// Loads each font that laid out text asks for, and says whether there was one.
pub fn load_fonts() -> bool {
    let wanted = FONTS.with_borrow_mut(|fonts| {
        let all = std::mem::take(&mut fonts.waiting);
        let (wanted, waiting): (Vec<_>, Vec<_>) = all.into_iter().partition(|font| {
            fonts.families.contains(&font.family) && font.ranges.as_ref().is_none_or(|ranges| fonts.has_any_of(ranges))
        });
        fonts.waiting = waiting;
        wanted
    });
    let any = !wanted.is_empty();
    for font in wanted {
        (font.load)();
    }
    any
}

fn subset(family: &str, place: usize) -> String {
    format!("{family}\u{1}{place}")
}

/// The name the font's file is known by, when it has only the characters of `ranges`: a family is looked up by name, and
/// then only its one best face is asked for a character.
pub(crate) fn subset_name(family: &str, ranges: &[RangeInclusive<u32>]) -> String {
    SUBSETS.with_borrow_mut(|all| {
        let of = all.entry(family.to_lowercase()).or_default();
        let place = of.iter().position(|one| one == ranges).unwrap_or_else(|| {
            of.push(ranges.to_vec());
            of.len() - 1
        });
        subset(family, place)
    })
}

/// The names to look a family up by.
pub(crate) fn names_of(family: &str) -> Vec<String> {
    let small = family.to_lowercase();
    let parts = SUBSETS.with_borrow(|all| all.get(&small).map_or(0, Vec::len));
    FONTS.with_borrow_mut(|fonts| fonts.families.insert(small));
    (0..parts).map(|place| subset(family, place)).chain([family.to_owned()]).collect()
}

/// Marks the box that stands for the start of an inline element, and the one for its end.
pub(crate) const START: u64 = 1 << 62;
pub(crate) const END: u64 = 1 << 63;

/// The element whose edge an inline box is, and whether it is its end.
pub fn edge_of(id: u64) -> Option<(NodeId, bool)> {
    (id & (START | END) != 0).then(|| (NodeId::from_u64(id & !(START | END)), id & END != 0))
}

/// The margins of an inline element at its start and end.
pub(crate) fn margins(node: &Node) -> (f32, f32) {
    let length = |margin: &style::values::computed::Margin| match margin {
        style::values::generics::length::GenericMargin::LengthPercentage(length) => length.to_length().map_or(0.0, |length| length.px()),
        _ => 0.0,
    };
    node.primary_styles().map_or((0.0, 0.0), |styles| {
        let margin = styles.get_margin();
        (length(&margin.margin_left), length(&margin.margin_right))
    })
}

/// What margin, border and padding of an inline element take at its start and end.
pub(crate) fn edges(node: &Node) -> (f32, f32) {
    let Some(styles) = node.primary_styles() else { return (0.0, 0.0) };
    let (border, padding, margins) = (styles.get_border(), styles.get_padding(), margins(node));
    let padded = |padding: &style::values::computed::NonNegativeLengthPercentage| padding.0.to_length().map_or(0.0, |length| length.px());
    let side = |style: style::values::specified::BorderStyle, width: &style::values::computed::BorderSideWidth| {
        if style.none_or_hidden() { 0.0 } else { width.0.to_f32_px() }
    };
    (
        margins.0 + side(border.border_left_style, &border.border_left_width) + padded(&padding.padding_left),
        margins.1 + side(border.border_right_style, &border.border_right_width) + padded(&padding.padding_right),
    )
}

impl LayoutPassState<'_> {
    /// The size a box takes that is laid out as if it were empty, which a query container is too: its width when its
    /// parent asks how wide its content is, and its height when nothing else says it.
    pub(crate) fn contained_size(&self, node_id: NodeId, inputs: &taffy::LayoutInput) -> taffy::Size<Option<f32>> {
        use taffy::{CoreStyle, MaybeResolve, ResolveOrZero};
        let node = &self.nodes[node_id];
        let Some((has_width, has_height)) = node.primary_styles().map(|styles| {
            let (kind, contain) = (*styles.get_box().get_container_type(), styles.get_box().slow_clone_contain());
            let is_whole = kind.contains(ContainerType::SIZE) || contain.contains(Contain::SIZE);
            (is_whole || kind.contains(ContainerType::INLINE_SIZE) || contain.contains(Contain::INLINE_SIZE), is_whole)
        }) else {
            return taffy::Size::NONE;
        };
        if !has_width {
            return taffy::Size::NONE;
        }
        let style = node.layout_style();
        let parent = inputs.parent_size;
        let around = style.padding().resolve_or_zero(parent.width, resolve_calc_value) + style.border().resolve_or_zero(parent.width, resolve_calc_value);
        let around = taffy::Size { width: around.left + around.right, height: around.top + around.bottom };
        let asks_width = inputs.known_dimensions.width.is_none() && !inputs.available_space.width.is_definite();
        let asks_height = has_height && inputs.known_dimensions.height.is_none() && style.aspect_ratio().is_none();
        let least = style.min_size().height.maybe_resolve(parent.height, resolve_calc_value).unwrap_or(0.0);
        taffy::Size {
            width: (asks_width && style.size().width.maybe_resolve(parent.width, resolve_calc_value).is_none()).then_some(around.width),
            height: (asks_height && style.size().height.maybe_resolve(parent.height, resolve_calc_value).is_none()).then_some(around.height.max(least)),
        }
    }
}

// ---- Elements in a line that hold nothing

/// Where in its line an element stands that has no text and no box: after what comes before it, and on which baseline.
pub(crate) fn place_of_empty(node: &Node, root: &Node, layout: &crate::text::parley::TextLayout) -> Option<(f32, f32)> {
    let scale = layout.layout.scale();
    let is_break = node.data.is_element_with_tag_name(&local_name!("br"));
    let index = before(node, root.id).and_then(|one| layout.offset_map.layout_range(one.as_u64())).map_or(0, |range| range.end);
    // A break ends its line, and everything else goes on where the next text does.
    let side = if is_break { parley::Affinity::Upstream } else { parley::Affinity::Downstream };
    let at = parley::Cursor::from_byte_index(&layout.layout, index, side).geometry(&layout.layout, 0.0);
    let middle = f64::midpoint(at.y0, at.y1) as f32;
    let line = layout.layout.lines().find(|line| line.metrics().block_max_coord > middle)?;
    (!layout.text.is_empty()).then(|| (at.x0 as f32 / scale, line.metrics().baseline / scale))
}

/// The last text or box of the same lines before a node.
fn before(node: &Node, root: NodeId) -> Option<NodeId> {
    let mut at = node;
    while at.id != root {
        let up = at.with(at.parent?);
        let place = up.children.iter().position(|id| *id == at.id)?;
        if let Some(found) = up.children[..place].iter().rev().find_map(|id| last_of(up.with(*id))) {
            return Some(found);
        }
        at = up;
    }
    None
}

fn last_of(node: &Node) -> Option<NodeId> {
    if matches!(node.data, NodeData::Text(_)) {
        return Some(node.id);
    }
    if !node.is_element() {
        return None;
    }
    if !node.is_non_atomic_inline() {
        return node.primary_styles().is_some_and(|styles| !styles.clone_display().is_none()).then_some(node.id);
    }
    node.children.iter().rev().find_map(|id| last_of(node.with(*id)))
}

/// Where a line that holds nothing starts, by how its text is aligned.
pub(crate) fn start_of_line(root: &Node) -> f32 {
    use style::values::computed::TextAlign;
    let width = root.unrounded_layout().content_box_size().width;
    match root.primary_styles().map(|styles| styles.clone_text_align()) {
        Some(TextAlign::Center | TextAlign::MozCenter) => width / 2.0,
        Some(TextAlign::Right | TextAlign::End | TextAlign::MozRight) => width,
        _ => 0.0,
    }
}

// ---- What a control looks like

impl Node {
    /// Whether the element's `color-scheme` asks for the dark colors of the browser.
    pub fn is_in_dark(&self) -> bool {
        use style::values::specified::color::ColorSchemeFlags;
        self.primary_styles().is_some_and(|styles| {
            let schemes = styles.get_inherited_ui().color_scheme.bits;
            schemes.contains(ColorSchemeFlags::DARK) && !schemes.contains(ColorSchemeFlags::LIGHT)
        })
    }

    /// Whether the control is disabled, by itself or by its fieldset.
    pub fn is_off(&self) -> bool {
        self.element_state().contains(ElementState::DISABLED) || is_in_disabled_fieldset(self)
    }

    pub fn is_unsure(&self) -> bool {
        self.element_state().contains(ElementState::INDETERMINATE)
    }

    pub fn is_chosen(&self) -> bool {
        self.element_state().contains(ElementState::CHECKED)
    }
}

// ---- Where text lies

impl BaseDocument {
    /// Where a part of a text lies in the window, one box for each line. An empty part has the box of a caret.
    pub fn text_rects(&self, id: NodeId, from: usize, to: usize) -> Vec<BoundingRect> {
        self.text_rects_in(id, from, to).unwrap_or_default()
    }

    fn text_rects_in(&self, id: NodeId, from: usize, to: usize) -> Option<Vec<BoundingRect>> {
        let node = self.nodes.get(id)?;
        let NodeData::Text(text) = &node.data else { return None };
        let holder = node.with(node.parent?);
        let root = node.inline_root_ancestor()?;
        let layout = root.element_data()?.inline_layout_data.as_deref()?;
        let place = |wanted: usize| layout.offset_map.layout_offset(id.as_u64(), crate::carets::byte_at(&text.content, wanted));
        let (start, end) = (place(from)?, place(to)?);
        if start == end {
            return if from != to || layout.text.is_empty() { None } else { Some(vec![self.caret(id, from, false)?.2]) };
        }
        let cursor = |at, side| parley::Cursor::from_byte_index(&layout.layout, at, side);
        let scale = f64::from(layout.layout.scale());
        let size = holder.primary_styles()?.get_font().font_size.used_size().px();
        let ((x, y), shift) = (self.text_origin(root, layout), line_shift(holder, root));
        let (x, y) = (x + f64::from(shift.0), y + f64::from(shift.1));
        let boxed = |left: f64, right: f64, line: usize| {
            let baseline = crate::carets::baseline_at(&layout.layout, line, start);
            let (up, down) = crate::carets::letters(&layout.layout, line, start, size);
            BoundingRect { x: x + left / scale, y: y + baseline - up, width: (right - left) / scale, height: up + down }
        };
        let whole = parley::Selection::new(cursor(start, parley::Affinity::Downstream), cursor(end, parley::Affinity::Upstream));
        // The space that a line ends with has no box of its own.
        let end = |line: usize| layout.layout.get(line).map(|line| line.metrics().clone()).filter(|line| line.hanging_advance > 0.0).map(|line| f64::from(line.offset + line.advance - line.hanging_advance));
        let mut parts: Vec<_> = whole.geometry(&layout.layout).into_iter().map(|(part, line)| (part.x0, end(line).map_or(part.x1, |end| part.x1.min(end)), line)).collect();
        if parts.iter().any(|(left, right, _)| left < right) {
            parts.retain(|(left, right, _)| left < right);
        }
        let found = parts.into_iter().map(|(left, right, line)| boxed(left, right.max(left), line));
        Some(found.map(|rect| self.transformed(root.id, rect).snapped()).collect())
    }
}

// ---- The marks of lists and summaries

/// The room that a mark inside a line takes at the line's start, as Chrome has it.
pub(crate) fn mark_width(mark: char, size: f32) -> Option<f32> {
    match mark {
        '•' | '◦' | '▪' => Some(size + 1.0 + bullet(size) as f32),
        '▾' | '▸' => Some(size * (0.66 + 0.4)),
        _ => None,
    }
}

/// How wide a bullet is, in whole pixels.
pub fn bullet(size: f32) -> i32 {
    ((size * 0.905).round() as i32 * 2 / 3 + 1) / 2
}

/// Whether the boxes of an element follow from an attribute itself, and not from a style.
pub(crate) fn shapes_boxes(node: &Node, attribute: &markup5ever::LocalName) -> bool {
    let Some(element) = node.element_data() else { return false };
    match &*element.name.local {
        "details" => &**attribute == "open",
        "select" => matches!(&**attribute, "size" | "multiple"),
        "textarea" => matches!(&**attribute, "rows" | "cols"),
        "input" => matches!(&**attribute, "size" | "type"),
        "ol" => matches!(&**attribute, "start" | "reversed"),
        "li" => &**attribute == "value",
        _ => &**attribute == "contenteditable",
    }
}

/// The summary of a `<details>` that is closed, which is all that shows of it.
pub(crate) fn only_shown(node: &Node) -> Option<Option<NodeId>> {
    let element = node.element_data().filter(|element| element.name.local == local_name!("details"))?;
    if element.attr(local_name!("open")).is_some() {
        return None;
    }
    Some(node.children.iter().copied().find(|id| node.with(*id).data.is_element_with_tag_name(&local_name!("summary"))))
}

impl BaseDocument {
    /// Keeps what stands under this top from loading, or lets it load.
    pub fn hold_still(&mut self, top: NodeId, is_still: bool) {
        if is_still { self.held.still.insert(top) } else { self.held.still.remove(&top) };
    }

    pub fn is_still(&self, id: NodeId) -> bool {
        let mut top = id;
        while let Some(up) = self.nodes.get(top).and_then(Node::dom_parent) {
            top = up;
        }
        self.held.still.contains(&top)
    }
}

// ---- What a canvas draws

impl BaseDocument {
    /// Shapes a text in a font that no element has.
    pub fn shape_words(&mut self, families: &str, size: f32, weight: f32, is_italic: bool, spacing: f32, text: &str) -> parley::Layout<TextBrush> {
        let mut fonts = self.font_ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut builder = self.layout_ctx.ranged_builder(&mut fonts, text, 1.0, false);
        builder.push_default(parley::FontFamily::from(families));
        builder.push_default(parley::StyleProperty::FontSize(crate::text::parley::stylo_to_parley::shaped_size(size)));
        builder.push_default(parley::FontWeight::new(weight));
        builder.push_default(parley::StyleProperty::LetterSpacing(spacing));
        if is_italic {
            builder.push_default(parley::FontStyle::Italic);
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(None);
        layout
    }

    /// Shows a picture in a `<canvas>`.
    pub fn hold_picture(&mut self, id: NodeId, picture: crate::node::ImageData) {
        if let Some(element) = self.nodes.get_mut(id).and_then(Node::element_data_mut) {
            element.special_data = crate::node::SpecialElementData::Image(Box::new(picture));
        }
    }
}

impl BaseDocument {
    /// The red, green, blue and alpha of a color as a style writes it.
    pub fn read_color(&self, text: &str) -> Option<[f64; 4]> {
        use style::values::specified::Color;
        let context = self.stylo_parser_context(style::stylesheets::CssRuleType::Style);
        let color = Color::parse_and_compute(&context, &mut cssparser::Parser::new(text), Some(self.stylist.device())).ok()?;
        let srgb = color.resolve_to_absolute(&style::color::AbsoluteColor::BLACK).to_color_space(style::color::ColorSpace::Srgb);
        Some(srgb.raw_components().map(f64::from))
    }
}
