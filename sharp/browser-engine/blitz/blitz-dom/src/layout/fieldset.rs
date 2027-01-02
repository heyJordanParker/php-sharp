//! A fieldset's legend, which stands in the line of its upper border.

use markup5ever::local_name;
use taffy::{
    AvailableSpace, CoreStyle, LayoutInput, LayoutOutput, LayoutPartialTree, Line, MaybeResolve, Rect, RequestedAxis, ResolveOrZero, RunMode, Size,
    SizingMode,
};

use super::{LayoutPassState, resolve_calc_value, taffy_node_id};
use crate::NodeId;
use crate::node::Node;

impl Node {
    /// The legend that stands in the border of this fieldset.
    fn border_legend(&self) -> Option<&Self> {
        if !self.data.is_element_with_tag_name(&local_name!("fieldset")) {
            return None;
        }
        let mut children = self.children.iter().map(|id| self.with(*id));
        let legend = children.find(|child| child.data.is_element_with_tag_name(&local_name!("legend")) && child.is_in_flow())?;
        // While the rest is laid out, the legend is not among it.
        self.layout_children.borrow().as_ref()?.contains(&legend.id).then_some(legend)
    }

    pub(super) fn is_in_flow(&self) -> bool {
        use style::computed_values::position::T as Position;
        self.primary_styles().is_some_and(|styles| {
            let style = styles.get_box();
            !style.float.is_floating() && !matches!(style.position, Position::Absolute | Position::Fixed) && !style.display.is_none()
        })
    }

    /// How much lower a fieldset's content starts than its border alone would let it, for its legend.
    pub(crate) fn legend_room(&self) -> f32 {
        self.border_legend().map_or(0.0, |legend| {
            let layout = legend.unrounded_layout();
            (layout.size.height + layout.margin.top + layout.margin.bottom - self.unrounded_layout().border.top).max(0.0)
        })
    }

    /// How far below its top a fieldset draws its border, and the place in it that the legend takes: left, top, right, bottom.
    pub fn legend_gap(&self) -> Option<(f64, [f64; 4])> {
        let layout = self.border_legend()?.final_layout();
        let (left, top) = (f64::from(layout.location.x), f64::from(layout.location.y));
        let (width, height) = (f64::from(layout.size.width), f64::from(layout.size.height));
        let border = f64::from(self.final_layout().border.top);
        Some(((top + (height - border) / 2.0).max(0.0).floor(), [left, top, left + width, top + height]))
    }
}

impl LayoutPassState<'_> {
    /// Lays out a fieldset without its legend, and then moves what is in it below the legend.
    pub(super) fn fieldset_layout(&mut self, id: NodeId, inputs: LayoutInput) -> Option<LayoutOutput> {
        let legend = self.nodes[id].border_legend()?.id;
        let all = self.nodes[id].layout_children.borrow().clone();
        if let Some(children) = self.nodes[id].layout_children.borrow_mut().as_mut() {
            children.retain(|child| *child != legend);
        }
        let output = self.around_legend(id, legend, inputs);
        *self.nodes[id].layout_children.borrow_mut() = all;
        Some(output)
    }

    fn around_legend(&mut self, id: NodeId, legend: NodeId, inputs: LayoutInput) -> LayoutOutput {
        let parent = inputs.parent_size.width;
        let (padding, border, has_height) = {
            let style = self.nodes[id].layout_style();
            (
                style.padding().resolve_or_zero(parent, resolve_calc_value),
                style.border().resolve_or_zero(parent, resolve_calc_value),
                style.size().height.maybe_resolve(inputs.parent_size.height, resolve_calc_value).is_some(),
            )
        };
        let sides = padding.left + padding.right + border.left + border.right;
        let size_in = |this: &mut Self, width: AvailableSpace, run_mode| {
            let wide = width.into_option();
            let inputs = LayoutInput {
                run_mode,
                sizing_mode: SizingMode::InherentSize,
                axis: RequestedAxis::Both,
                known_dimensions: {
                    let style = this.nodes[legend].layout_style();
                    let size = style.size().maybe_resolve(Size { width: wide, height: None }, resolve_calc_value);
                    let more = style.padding().resolve_or_zero(wide, resolve_calc_value) + style.border().resolve_or_zero(wide, resolve_calc_value);
                    let more = if style.box_sizing() == taffy::BoxSizing::ContentBox { more.sum_axes() } else { Size::ZERO };
                    Size { width: size.width.map(|one| one + more.width), height: size.height.map(|one| one + more.height) }
                },
                known_dimensions_are_definite: Size { width: true, height: true },
                parent_size: Size { width: wide, height: None },
                available_space: Size { width, height: AvailableSpace::MaxContent },
                vertical_margins_are_collapsible: Line::FALSE,
                ..inputs
            };
            this.compute_child_layout(taffy_node_id(legend), inputs).size
        };
        let margins = |this: &Self, width: f32| this.nodes[legend].layout_style().margin().map(|one| one.maybe_resolve(width, resolve_calc_value));

        let known = inputs.known_dimensions.width;
        let room = known.map_or_else(|| inputs.available_space.width, AvailableSpace::Definite);
        let inner = room.map_definite_value(|width| (width - sides).max(0.0));
        let size = size_in(self, inner, RunMode::ComputeSize);
        let around = margins(self, inner.into_option().unwrap_or(0.0)).map(|one| one.unwrap_or(0.0));
        let high = size.height + around.top + around.bottom;
        let extra = (high - border.top).max(0.0);

        let mut inside = inputs;
        if !has_height {
            inside.known_dimensions.height = inputs.known_dimensions.height.map(|height| (height - extra).max(0.0));
        }
        let mut output = self.dispatch_child_layout(taffy_node_id(id), inside, None);
        output.size.height += extra;
        output.baselines.first = output.baselines.first.map(|one| one + extra);
        output.baselines.last = output.baselines.last.map(|one| one + extra);
        if known.is_none() {
            output.size.width = output.size.width.max(size.width + around.left + around.right + sides);
        }
        if inputs.run_mode != RunMode::PerformLayout {
            return output;
        }

        let children = self.nodes[id].layout_children.borrow().clone().unwrap_or_default();
        for child in children {
            if self.nodes[child].oof_containing_block.get().is_none() {
                self.nodes[child].unrounded_layout_mut().location.y += extra;
            }
        }
        let width = (output.size.width - sides).max(0.0);
        let size = size_in(self, AvailableSpace::Definite(width), RunMode::PerformLayout);
        let given = margins(self, width);
        let left = (width - size.width - given.left.unwrap_or(0.0) - given.right.unwrap_or(0.0)).max(0.0);
        let start = match (given.left, given.right) {
            (None, None) => left / 2.0,
            (None, Some(_)) => left,
            (Some(margin), _) => margin,
        };
        let style = self.nodes[legend].layout_style();
        let (inset, edge) = (style.padding().resolve_or_zero(Some(width), resolve_calc_value), style.border().resolve_or_zero(Some(width), resolve_calc_value));
        drop(style);
        let layout = self.nodes[legend].unrounded_layout_mut();
        *layout = taffy::Layout::with_order(0);
        layout.size = size;
        (layout.padding, layout.border) = (inset, edge);
        layout.margin = Rect { left: start, right: given.right.unwrap_or(0.0), top: around.top, bottom: around.bottom };
        layout.location.x = border.left + padding.left + start;
        layout.location.y = if extra > 0.0 || high >= border.top { around.top } else { (border.top - size.height) / 2.0 };
        output
    }
}
