//! Inline elements with blocks in them. What stands before, between and after the blocks goes into the lines of the box
//! around the element, and the blocks stand between those lines.

use style::properties::ComputedValues;
use stylo_taffy::CopyStyleGetters;

use super::construct::{ChildFlow, LayoutChildren, collect_child, flush_pseudo_elements};
use super::damage::{CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC};
use super::replaced::is_inline_box_element;
use crate::document::BoundingRect;
use crate::node::{Node, NodeFlags};
use crate::{BaseDocument, NodeId};

/// What becomes of an element at a place in a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Start,
    /// It goes on after a block.
    Again,
    End,
}

/// A place among the children of a box of lines, where a split element starts, goes on or ends.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub(crate) at: usize,
    pub(crate) element: NodeId,
    pub(crate) mark: Mark,
}

/// Whether a style makes of its element more than letters in a line, so that all of it stays one box.
fn holds_together(styles: &ComputedValues) -> bool {
    use style::computed_values::position::T as Position;
    let own = styles.get_box();
    own.position != Position::Static || styles.get_effects().opacity != 1.0 || !styles.get_effects().filter.0.is_empty() || own.will_change.bits != Default::default()
}

impl Node {
    /// Whether this is an inline element with blocks in it, whose parts stand in several boxes of lines.
    pub fn is_split(&self) -> bool {
        self.flags.contains(NodeFlags::IS_SPLIT)
    }

    /// Whether the blocks in this inline element can stand between the lines around it.
    pub(super) fn can_split(&self) -> bool {
        self.element_data().is_some_and(|element| !is_inline_box_element(&element.name.local))
            && self.primary_styles().is_some_and(|styles| styles.clone_display().is_inline_flow() && !holds_together(&styles))
            && self.is_or_contains_block()
    }

    /// The split elements of which a part stands in this box of lines, each once.
    pub fn split_elements(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.places.iter().filter(|place| place.mark != Mark::End).map(|place| place.element)
    }

    /// Whether a part of `element` stands in this box of lines.
    fn has_part_of(&self, element: NodeId) -> bool {
        self.places.iter().any(|place| place.element == element)
    }

    fn is_inside(&self, element: NodeId) -> bool {
        let mut up = self.parent;
        while let Some(id) = up {
            if id == element {
                return true;
            }
            up = self.with(id).parent;
        }
        false
    }
}

impl LayoutChildren {
    /// Marks a place in the line that is open.
    fn mark(&mut self, doc: &mut BaseDocument, element: NodeId, mark: Mark) {
        if let Some(line) = self.anonymous_block_id {
            let at = doc.nodes[line].children.len();
            doc.nodes[line].places.push(Place { at, element, mark });
        }
    }

    /// Puts the children of an inline element with blocks in it among those of the box around it.
    pub(super) fn push_split(&mut self, doc: &mut BaseDocument, container: NodeId, element: NodeId, needs_wrap: super::construct::NeedsWrap) {
        flush_pseudo_elements(doc, element);
        let node = &mut doc.nodes[element];
        *node.display_constructed_as_mut() = node.display_style().unwrap_or(style::values::computed::Display::Inline);
        node.flags.reset_construction_flags();
        node.flags.insert(NodeFlags::IS_SPLIT);
        node.layout_parent.set(Some(container));
        node.layout_children.borrow_mut().take();
        node.remove_damage(CONSTRUCT_BOX | CONSTRUCT_DESCENDENT | CONSTRUCT_FC);
        if let Some(element) = node.element_data_mut() {
            element.take_inline_layout();
        }
        let (start, end) = crate::held::edges(&doc.nodes[element]);
        if start != 0.0 {
            self.open_line(container, doc);
        }
        self.mark(doc, element, Mark::Start);
        self.split.push(element);
        doc.iter_children_and_pseudos_mut(element, |child, doc| collect_child(doc, child, container, self, ChildFlow::Block, needs_wrap));
        if end != 0.0 {
            self.open_line(container, doc);
        }
        self.mark(doc, element, Mark::End);
        self.split.pop();
        if self.anonymous_block_id.is_none() {
            self.ended.push(element);
        }
    }

    /// Whether the line that is open holds an edge of an element that takes room.
    pub(super) fn has_edge(&self, doc: &BaseDocument, line: NodeId) -> bool {
        doc.nodes[line].places.iter().any(|place| {
            let (start, end) = crate::held::edges(&doc.nodes[place.element]);
            place.mark == Mark::Start && start != 0.0 || place.mark == Mark::End && end != 0.0
        })
    }
}

impl BaseDocument {
    /// Where the parts of a split element and the blocks in it lie in the window.
    pub(crate) fn split_rects(&self, node: &Node) -> Vec<BoundingRect> {
        let Some(holder) = node.layout_parent.get().and_then(|id| self.nodes.get(id)) else { return Vec::new() };
        let (place, layout) = self.physical_unrounded_geometry(holder.id);
        let scroll = self.client_scroll_offset(holder);
        let inset = layout.padding + layout.border;
        let (left, width) = (f64::from(place.x + inset.left) - scroll.x, f64::from(layout.size.width - inset.left - inset.right));
        let children = holder.layout_children.borrow();
        let mut rects = Vec::new();
        for child in children.iter().flatten().filter_map(|id| self.nodes.get(*id)) {
            if child.has_part_of(node.id) {
                rects.extend(self.rects_in(node, child));
            } else if !child.is_out_of_line() && child.is_inside(node.id) {
                let own = child.unrounded_layout();
                rects.push(BoundingRect { x: left, y: f64::from(place.y + own.location.y) - scroll.y, width, height: f64::from(own.size.height) });
            }
        }
        rects
    }
}
