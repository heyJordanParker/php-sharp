//! How far a box scrolls past the margins of what is in it.

use style::values::specified::box_::DisplayInside;
use taffy::{CoreStyle, LayoutOutput, NodeId as TaffyId};

use super::{LayoutPassState, dom_node_id};
use crate::node::Node;

impl Node {
    /// What the margins at this box's lower end take, when it is the last in its box: the largest and the smallest.
    fn end_margins(&self) -> (f32, f32) {
        let layout = self.unrounded_layout();
        let own = (layout.margin.bottom.max(0.0), layout.margin.bottom.min(0.0));
        let goes_on = layout.padding.bottom == 0.0
            && layout.border.bottom == 0.0
            && self.is_in_flow()
            && self.primary_styles().is_some_and(|styles| styles.get_box().display.inside() == DisplayInside::Flow && !styles.get_box().overflow_y.is_scrollable())
            && self.layout_style().size().height.is_auto();
        let children = self.layout_children.borrow();
        let last = goes_on.then(|| children.iter().flatten().rev().map(|id| self.with(*id)).find(|child| child.is_in_flow())).flatten();
        last.map_or(own, |last| {
            let (most, least) = last.end_margins();
            (own.0.max(most), own.1.min(least))
        })
    }
}

impl LayoutPassState<'_> {
    /// A box that scrolls also shows the margins of what is in it, which `output` leaves out.
    pub(super) fn reach_over_margins(&self, id: TaffyId, output: &mut LayoutOutput) {
        let node = &self.nodes[dom_node_id(id)];
        if !node.is_scroll_container() {
            return;
        }
        let Some(children) = node.layout_children.borrow().clone() else { return };
        let (padding, border) = {
            use taffy::ResolveOrZero;
            let style = node.layout_style();
            let width = Some(output.size.width);
            (style.padding().resolve_or_zero(width, super::resolve_calc_value), style.border().resolve_or_zero(width, super::resolve_calc_value))
        };
        let was = output.scrollable_overflow_rect;
        let mut rect = was.rect();
        for child in children.iter().map(|id| &self.nodes[*id]).filter(|child| child.oof_containing_block.get().is_none()) {
            let layout = child.unrounded_layout();
            let (most, least) = child.end_margins();
            rect.bottom = rect.bottom.max(layout.location.y - border.top + layout.size.height + most + least + padding.bottom);
            if !was.is_reversed().x && layout.margin.right > 0.0 {
                rect.right = rect.right.max(layout.location.x - border.left + layout.size.width + layout.margin.right + padding.right);
            }
        }
        output.scrollable_overflow_rect = (rect, was.is_reversed()).into();
    }
}
