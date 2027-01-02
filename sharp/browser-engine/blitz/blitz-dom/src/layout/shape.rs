//! Boxes whose width says their height, by `aspect-ratio`. Their content makes them higher when it needs the room.

use style::values::computed::{Overflow, Size as StyloSize};
use style::values::generics::position::PreferredRatio;
use style::values::specified::box_::DisplayInside;
use stylo_taffy::CopyStyleGetters;
use taffy::{BlockContext, BoxSizing, CoreStyle, LayoutInput, LayoutOutput, MaybeResolve, RequestedAxis, ResolveOrZero, RunMode, Size};

use super::{LayoutPassState, dom_node_id, resolve_calc_value};
use crate::NodeId;
use crate::node::Node;

impl Node {
    /// Whether this box finds its own height by its shape, and the box around it says only how wide it is.
    pub(crate) fn shapes_itself(&self) -> bool {
        let Some(styles) = self.primary_styles() else { return false };
        let position = styles.get_position();
        if matches!(position.aspect_ratio.ratio, PreferredRatio::None) || !position.height.is_auto() || !position.min_height.is_auto() {
            return false;
        }
        // A flex container squeezes its items by their shape, and keeps its own whatever is in it.
        let around = self.layout_parent.get().and_then(|id| self.with(id).display_style()).map(|display| display.inside());
        if around == Some(DisplayInside::Flex) || styles.clone_display().inside() == DisplayInside::Flex {
            return false;
        }
        let is_open = matches!(styles.get_box().overflow_y, Overflow::Visible | Overflow::Clip);
        let is_wide = !position.width.is_auto() || matches!(around, Some(DisplayInside::Flow | DisplayInside::FlowRoot)) && !styles.get_box().position.is_absolutely_positioned();
        is_open && is_wide && (self.is_lost_with_shape() || !self.element_data().is_some_and(|element| element.is_replaced()))
    }

    /// Whether the height of something in this box is a share of it.
    fn shares_height(&self) -> bool {
        let has_share = |id: &NodeId| {
            self.with(*id).primary_styles().is_some_and(|styles| matches!(&styles.get_position().height, StyloSize::LengthPercentage(height) if height.0.has_percentage()))
        };
        self.layout_children.borrow().iter().flatten().any(has_share) || self.flags.is_inline_root() && self.children.iter().any(has_share)
    }
}

impl LayoutPassState<'_> {
    /// Lays out a box that finds its own height by its shape.
    pub(super) fn shaped_layout(&mut self, node_id: taffy::NodeId, mut inputs: LayoutInput, block_ctx: Option<&mut BlockContext<'_>>) -> LayoutOutput {
        let id: NodeId = dom_node_id(node_id);
        let asks = LayoutInput { run_mode: RunMode::ComputeSize, axis: RequestedAxis::Both, ..inputs };
        let found = self.layout_by_content(node_id, asks, None).size;
        let (height, most, shares) = {
            let node = &self.nodes[id];
            let style = node.layout_style();
            let parent = inputs.parent_size;
            let sides = style.padding().resolve_or_zero(parent.width, resolve_calc_value) + style.border().resolve_or_zero(parent.width, resolve_calc_value);
            let (beside, above) = (sides.left + sides.right, sides.top + sides.bottom);
            let shape = style.style.get_position().aspect_ratio;
            let ratio = stylo_taffy::convert::aspect_ratio(shape).unwrap_or(1.0);
            let is_whole = style.box_sizing() == BoxSizing::BorderBox;
            let height = if is_whole && !shape.auto { found.width / ratio } else { (found.width - beside).max(0.0) / ratio + above };
            let most = style.max_size().height.maybe_resolve(parent.height, resolve_calc_value).map(|most| if is_whole { most } else { most + above });
            (height.max(above), most, node.shares_height())
        };
        let known = |height: f32| Size { width: Some(found.width), height: Some(most.map_or(height, |most| height.min(most))) };
        if !shares {
            inputs.known_dimensions = known(height.max(found.height));
            return self.layout_by_content(node_id, inputs, block_ctx);
        }
        // What is a share of the height takes it from the shape, and the box grows when the rest stands below that.
        inputs.run_mode = RunMode::PerformLayout;
        inputs.known_dimensions = known(height);
        let mut output = self.layout_by_content(node_id, inputs, block_ctx);
        output.size.height = known(height.max(self.reach_of_content(id, inputs.parent_size.width))).height.unwrap_or(height);
        output
    }

    /// How high a box that was just laid out has to be for its lines and the boxes in it.
    fn reach_of_content(&self, id: NodeId, room: Option<f32>) -> f32 {
        let node = &self.nodes[id];
        let style = node.layout_style();
        let (padding, border) = (style.padding().resolve_or_zero(room, resolve_calc_value), style.border().resolve_or_zero(room, resolve_calc_value));
        let after = padding.bottom + border.bottom;
        if let Some(lines) = node.element_data().and_then(|element| element.inline_layout_data.as_deref()).filter(|_| node.flags.is_inline_root()) {
            return padding.top + border.top + lines.layout.height() / lines.layout.scale() + after;
        }
        let kids = node.layout_children.borrow();
        let ends = kids.iter().flatten().map(|id| self.nodes[*id].unrounded_layout()).map(|kid| kid.location.y + kid.size.height + kid.margin.bottom);
        ends.fold(0.0, f32::max) + after
    }
}
