//! A box that ends after so many lines, as `-webkit-line-clamp` says.

use style::values::specified::box_::{BoxOrient, DisplayInside};
use taffy::{CoreStyle, LayoutInput, LayoutOutput, MaybeMath, MaybeResolve, NodeId as TaffyId, ResolveOrZero, RunMode, Size};

use super::{LayoutPassState, dom_node_id, resolve_calc_value};
use crate::NodeId;
use crate::node::Node;

impl Node {
    /// After how many lines this box ends, when it does.
    pub(super) fn most_lines(&self) -> Option<usize> {
        let styles = self.primary_styles()?;
        let style = styles.get_box();
        let lines = style._webkit_line_clamp.max_lines.lines_value()?.0;
        let is_clamped = style.display.inside() == DisplayInside::FlowRoot && styles.get_column()._webkit_box_orient == BoxOrient::Vertical;
        is_clamped.then(|| usize::try_from(lines).unwrap_or(1))
    }

    /// How far below this box's top the last of its `left` lines ends, when its text starts at `top`. Takes the lines it
    /// finds off `left`.
    fn end_of_line(&self, left: &mut usize, top: f32) -> Option<f32> {
        if let Some(layout) = self.element_data().and_then(|element| element.inline_layout_data.as_deref()) {
            let count = layout.layout.len();
            if count < *left {
                *left -= count;
                return None;
            }
            let line = layout.layout.lines().nth(*left - 1)?;
            return Some(top + line.metrics().block_max_coord / layout.layout.scale());
        }
        let children = self.layout_children.borrow();
        children.as_ref()?.iter().map(|id| self.with(*id)).filter(|child| child.goes_on_with_lines()).find_map(|child| {
            let place = child.unrounded_layout();
            child.end_of_line(left, place.border.top + place.padding.top).map(|end| place.location.y + end)
        })
    }

    /// Whether the lines in this box are those of the box around it.
    fn goes_on_with_lines(&self) -> bool {
        self.oof_containing_block.get().is_none()
            && self.primary_styles().is_none_or(|styles| !styles.get_box().float.is_floating() && styles.get_box().display.inside() == DisplayInside::Flow)
    }
}

impl LayoutPassState<'_> {
    /// Lays out a box that ends after so many `lines`. What comes after them stands below its end.
    pub(super) fn clamped_layout(&mut self, id: TaffyId, lines: usize, inputs: LayoutInput) -> LayoutOutput {
        let basis = self.orthogonal_percent_basis_of(dom_node_id(id));
        if inputs.known_dimensions.height.is_some() {
            return self.lay_out_inside(id, inputs, basis, None);
        }
        // Only lines that were laid out have an end.
        let whole = LayoutInput { run_mode: RunMode::PerformLayout, ..inputs };
        let output = self.lay_out_inside(id, whole, basis, None);
        let node = &self.nodes[dom_node_id(id)];
        let parent = inputs.parent_size;
        let style = node.layout_style();
        let padding = style.padding().resolve_or_zero(parent.width, resolve_calc_value);
        let border = style.border().resolve_or_zero(parent.width, resolve_calc_value);
        let (above, below) = (border.top + padding.top, border.bottom + padding.bottom);
        let more = if style.box_sizing() == taffy::BoxSizing::ContentBox { above + below } else { 0.0 };
        if style.size().height.maybe_resolve(parent.height, resolve_calc_value).is_some() {
            return output;
        }
        let least = style.min_size().height.maybe_resolve(parent.height, resolve_calc_value).maybe_add(more);
        let most = style.max_size().height.maybe_resolve(parent.height, resolve_calc_value).maybe_add(more);
        drop(style);
        let mut left = lines;
        let Some(end) = node.end_of_line(&mut left, above) else { return output };
        let height = (end + below).maybe_clamp(least, most);
        if height >= output.size.height {
            return output;
        }
        if inputs.run_mode != RunMode::PerformLayout {
            return LayoutOutput { size: Size { height, ..output.size }, ..output };
        }
        let known = Size { width: Some(output.size.width), height: Some(height) };
        let mut shown = self.lay_out_inside(id, LayoutInput { known_dimensions: known, ..inputs }, basis, None);
        let (less, reach) = self.end_boxes(dom_node_id(id), &mut { lines }).unwrap_or((0.0, 0.0));
        let mut rect = output.scrollable_overflow_rect.rect();
        rect.bottom = (rect.bottom - less).max(reach);
        shown.scrollable_overflow_rect = (rect, output.scrollable_overflow_rect.is_reversed()).into();
        shown
    }

    /// Ends each box in `id` where its last line ends, and moves what follows up to it. Says by how much, and how far
    /// below the top of `id` the lines reach that come after. Takes the lines it finds off `left`.
    fn end_boxes(&mut self, id: NodeId, left: &mut usize) -> Option<(f32, f32)> {
        let children = self.nodes[id].layout_children.borrow().clone()?;
        for (at, child) in children.iter().enumerate() {
            let node = &self.nodes[*child];
            if !node.goes_on_with_lines() {
                continue;
            }
            let place = *node.unrounded_layout();
            let has_lines = node.element_data().is_some_and(|element| element.inline_layout_data.is_some());
            let ended = if has_lines {
                let below = place.border.bottom + place.padding.bottom;
                node.end_of_line(left, place.border.top + place.padding.top).map(|end| (place.size.height - end - below, place.size.height - below))
            } else {
                self.end_boxes(*child, left)
            };
            let Some((less, reach)) = ended else { continue };
            self.nodes[*child].unrounded_layout_mut().size.height -= less;
            for next in &children[at + 1..] {
                if self.nodes[*next].oof_containing_block.get().is_none() {
                    self.nodes[*next].unrounded_layout_mut().location.y -= less;
                }
            }
            return Some((less, place.location.y + reach));
        }
        None
    }
}
