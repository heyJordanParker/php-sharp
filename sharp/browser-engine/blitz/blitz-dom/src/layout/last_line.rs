//! Where the text of a box starts and ends.

use style::selector_parser::PseudoElement;
use style::values::specified::box_::DisplayInside;

use crate::node::Node;

/// Which line of a box counts.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum End {
    First,
    Last,
}

impl Node {
    /// The baseline of the first or the last line in this box, down from its top, once it was laid out.
    pub(super) fn line(&self, end: End) -> Option<f32> {
        let layout = self.unrounded_layout();
        if self.flags.is_inline_root() {
            let text = self.element_data()?.inline_layout_data.as_deref()?;
            let mut lines = text.layout.lines().filter(|line| !line.is_empty());
            let line = if end == End::First { lines.next() } else { lines.last() }?;
            return Some(layout.border.top + layout.padding.top + text.block_offset + line.metrics().baseline / text.layout.scale());
        }
        let children = self.layout_children.borrow();
        let inside = self.primary_styles()?.get_box().display.inside();
        let line_of = |child: &Node, end: End| {
            let layout = child.unrounded_layout();
            let is_cut = child.is_scroll_container();
            let line = if is_cut { Some(layout.size.height + layout.margin.bottom) } else { child.line(end) };
            line.map(|line| layout.location.y + line)
        };
        let mut boxes = children.iter().flatten().map(|id| self.with(*id)).filter(|child| child.is_in_flow());
        match inside {
            DisplayInside::Flow | DisplayInside::FlowRoot if end == End::Last => boxes.rev().find_map(|child| line_of(child, end)),
            DisplayInside::Flow | DisplayInside::FlowRoot => boxes.find_map(|child| line_of(child, end)),
            // Chrome asks a table for none, and every other box for its first.
            DisplayInside::Table => None,
            _ => line_of(boxes.next()?, End::First),
        }
    }

    /// Whether the first line of this box is the first of the element it belongs to, which a box of no element that
    /// stands after others is not.
    pub(super) fn starts_its_block(&self) -> bool {
        let is_made = self.primary_styles().is_some_and(|styles| styles.pseudo() == Some(PseudoElement::ServoAnonymousBox));
        let Some(parent) = self.layout_parent.get().filter(|_| is_made).map(|id| self.with(id)) else { return true };
        let is_flow = parent.primary_styles().is_some_and(|styles| matches!(styles.get_box().display.inside(), DisplayInside::Flow | DisplayInside::FlowRoot | DisplayInside::TableCell));
        let children = parent.layout_children.borrow();
        let first = children.iter().flatten().find(|id| parent.with(**id).is_in_flow());
        !is_flow || first.is_none_or(|first| *first == self.id)
    }
}
