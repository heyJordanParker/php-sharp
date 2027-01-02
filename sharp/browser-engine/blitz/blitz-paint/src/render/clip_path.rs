use super::ElementCx;
use kurbo::{Affine, BezPath, Rect};

impl ElementCx<'_, '_> {
    /// The rectangle of the CSS 2 `clip` property, in scaled pixels from the border box.
    pub(super) fn css_clip_rect(&self) -> Option<Rect> {
        let size = self.node.final_layout().size.map(f64::from);
        blitz_dom::clip::css_clip(&self.style, size).map(|rect| rect.scale_from_origin(self.scale))
    }

    /// The shape of the `clip-path`, in CSS pixels from the border box.
    pub(super) fn clip_path_shape(&self) -> Option<BezPath> {
        let unscaled = |rect: Rect| Affine::scale(1.0 / self.scale).transform_rect_bbox(rect);
        let boxes = [self.frame.border_box, self.frame.padding_box(), self.frame.content_box()].map(unscaled);
        blitz_dom::clip::clip_path_shape(&self.style, boxes)
    }
}
