//! Least and most widths that a box's own content says, such as `min-width: max-content`.

use taffy::{AvailableSpace, CoreStyle, LayoutInput, LayoutPartialTree, Line, NodeId as TaffyId, RequestedAxis, ResolveOrZero, RunMode, Size, SizingMode};
use style::values::computed::{MaxSize, Size as StyloSize};

use super::{LayoutPassState, dom_node_id, resolve_calc_value, taffy_node_id};
use crate::NodeId;
use crate::node::Node;

#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Least,
    Most,
    Room,
}

/// By which size of its content a box says its least and its most width.
fn limits(node: &Node) -> (Option<By>, Option<By>) {
    let Some(styles) = node.primary_styles() else { return (None, None) };
    let position = styles.get_position();
    let least = match &position.min_width {
        StyloSize::MinContent => Some(By::Least),
        StyloSize::MaxContent => Some(By::Most),
        StyloSize::FitContent => Some(By::Room),
        _ => None,
    };
    let most = match &position.max_width {
        MaxSize::MinContent => Some(By::Least),
        MaxSize::MaxContent => Some(By::Most),
        MaxSize::FitContent => Some(By::Room),
        _ => None,
    };
    (least, most)
}

impl LayoutPassState<'_> {
    /// Measures the children of a box that say their limits by their content, when the document has such.
    pub(super) fn measure_limits(&mut self, id: NodeId, inputs: &LayoutInput) {
        let Some(children) = self.nodes[id].layout_children.borrow().clone() else { return };
        let wanting: Vec<_> = children.into_iter().filter(|child| limits(&self.nodes[*child]) != (None, None)).collect();
        if wanting.is_empty() {
            return;
        }
        let around = {
            let style = self.nodes[id].layout_style();
            let sides = style.padding().resolve_or_zero(inputs.parent_size.width, resolve_calc_value) + style.border().resolve_or_zero(inputs.parent_size.width, resolve_calc_value);
            sides.left + sides.right
        };
        let room = inputs.known_dimensions.width.or(inputs.available_space.width.into_option()).map(|width| width - around);
        for child in wanting {
            self.measure_limit(child, room);
        }
    }

    /// Measures one box that stands in `room`, which is not known while its content alone counts.
    pub(super) fn measure_limit(&mut self, child: NodeId, room: Option<f32>) {
        let (least, most) = limits(&self.nodes[child]);
        if (least, most) == (None, None) {
            return;
        }
        let mut width = |space| {
            let inputs = LayoutInput {
                run_mode: RunMode::ComputeSize,
                sizing_mode: SizingMode::ContentSize,
                axis: RequestedAxis::Horizontal,
                known_dimensions: Size::NONE,
                known_dimensions_are_definite: Size { width: true, height: true },
                parent_size: Size { width: room, height: None },
                available_space: Size { width: space, height: AvailableSpace::MaxContent },
                vertical_margins_are_collapsible: Line::FALSE,
            };
            self.compute_child_layout(taffy_node_id(child), inputs).size.width
        };
        let (narrow, wide) = (width(AvailableSpace::MinContent), width(AvailableSpace::MaxContent));
        let inside = {
            let style = self.nodes[child].layout_style();
            if style.box_sizing() == taffy::BoxSizing::ContentBox {
                let sides = style.padding().resolve_or_zero(room, resolve_calc_value) + style.border().resolve_or_zero(room, resolve_calc_value);
                sides.left + sides.right
            } else {
                0.0
            }
        };
        let size = |by: By| {
            (match by {
                By::Least => narrow,
                By::Most => wide,
                By::Room => room.map_or(wide, |room| wide.min(room.max(narrow))),
            } - inside)
                .max(0.0)
        };
        let found = (least.map(size), most.map(size));
        self.nodes[child].limits.set(found);
    }

    pub(super) fn limits_of_children(&mut self, id: TaffyId, inputs: &LayoutInput) {
        if self.doc.held.has_limits {
            self.measure_limits(dom_node_id(id), inputs);
        }
    }
}
