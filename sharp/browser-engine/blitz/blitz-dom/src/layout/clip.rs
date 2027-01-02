//! What a box cuts off: its overflow, its `clip-path` and its `clip`. The painter and the hit test ask the same.

use anyrender::{NonUniformRoundedRect, NonUniformRoundedRectRadii};
use blitz_traits::node_id::NodeId;
use kurbo::{BezPath, Circle, Ellipse, Point, Rect, Shape, SvgArc, Vec2};
use style::properties::ComputedValues;
use style::values::computed::basic_shape::{BasicShape, ClipPath};
use style::values::computed::{
    Angle, BorderCornerRadius, BorderRadius, CSSPixelLength, LengthPercentage,
};
use style::values::generics::basic_shape::{
    ArcSize, ArcSweep, AxisEndPoint, CommandEndPoint, ControlPoint, ControlReference,
    GenericBasicShape, GenericPathOrShapeFunction, GenericShapeCommand, GenericShapeRadius,
    ShapeBox, ShapeGeometryBox,
};
use style::values::generics::position::{GenericPosition, GenericPositionOrAuto};
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use style::computed_values::overflow_x::T as Overflow;
use stylo_taffy::CopyStyleGetters;

use crate::{Node, NodeTree};

/// Which of the boxes in a box are meant. One whose containing block lies farther out leaves the box that holds it:
/// nothing in between cuts it off, and it is still painted in its place there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    All,
    Staying,
    Leaving,
}

impl Part {
    /// What is meant of a box in the box, when any of it is.
    pub fn of(self, leaves: bool, node: &Node) -> Option<Self> {
        match self {
            Self::All => Some(Self::All),
            Self::Staying => (!leaves).then_some(Self::Staying),
            Self::Leaving if leaves => Some(Self::All),
            Self::Leaving => node.flags.holds_leaving().then_some(Self::Leaving),
        }
    }
}

impl Node {
    /// The axes in which this box cuts its overflow off.
    pub fn clipped_axes(&self) -> crate::Point<bool> {
        let none = crate::Point { x: false, y: false };
        let Some(styles) = self.primary_styles() else { return none };
        if self.is_root_element() || self.gives_its_overflow_to_the_window(&styles) {
            return none;
        }
        let box_style = styles.get_box();
        let contains_paint = box_style.slow_clone_contain().contains(style::values::computed::Contain::PAINT) && {
            let display = styles.clone_display();
            let is_part_of_table = display.outside() == DisplayOutside::InternalTable && display.inside() != DisplayInside::TableCell;
            !display.is_inline_flow() && !is_part_of_table
        };
        let is_replaced = self.element_data().is_some_and(|element| {
            element.raster_image_data().is_some() || element.sub_doc_data().is_some() || element.text_input_data().is_some()
        });
        if contains_paint || is_replaced {
            return crate::Point { x: true, y: true };
        }
        crate::Point {
            x: !matches!(box_style.overflow_x, Overflow::Visible),
            y: !matches!(box_style.overflow_y, Overflow::Visible),
        }
    }

    /// What is to be seen around this box when it is scrolled to.
    pub fn scroll_margin(&self) -> taffy::Rect<f64> {
        self.primary_styles().map_or(taffy::Rect { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0 }, |styles| {
            let margin = styles.get_margin();
            let px = |length: &CSSPixelLength| f64::from(length.px());
            taffy::Rect {
                left: px(&margin.scroll_margin_left),
                right: px(&margin.scroll_margin_right),
                top: px(&margin.scroll_margin_top),
                bottom: px(&margin.scroll_margin_bottom),
            }
        })
    }

    /// What stays free of what this box scrolls to, in a view of this size.
    pub fn scroll_padding(&self, width: f64, height: f64) -> taffy::Rect<f64> {
        use style::values::generics::length::GenericLengthPercentageOrAuto as OrAuto;
        self.primary_styles().map_or(taffy::Rect { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0 }, |styles| {
            let padding = styles.get_padding();
            let px = |one: &style::values::computed::NonNegativeLengthPercentageOrAuto, of: f64| match one {
                OrAuto::Auto => 0.0,
                OrAuto::LengthPercentage(one) => resolve_lp(&one.0, of),
            };
            taffy::Rect {
                left: px(&padding.scroll_padding_left, width),
                right: px(&padding.scroll_padding_right, width),
                top: px(&padding.scroll_padding_top, height),
                bottom: px(&padding.scroll_padding_bottom, height),
            }
        })
    }

    /// Whether this is a `body` whose overflow is the window's, as the root element says nothing of its own.
    pub(crate) fn gives_its_overflow_to_the_window(&self, styles: &ComputedValues) -> bool {
        let says_nothing = |styles: &ComputedValues| {
            let style = styles.get_box();
            matches!((style.overflow_x, style.overflow_y), (Overflow::Visible, Overflow::Visible))
        };
        self.data.is_element_with_tag_name(&markup5ever::local_name!("body"))
            && !says_nothing(styles)
            && self.parent.map(|id| self.with(id)).is_some_and(|up| up.is_root_element() && up.primary_styles().is_some_and(|styles| says_nothing(&styles)))
    }

    /// The border box with its round corners, in CSS pixels from its own corner.
    fn border_shape(&self, styles: &ComputedValues) -> NonUniformRoundedRect {
        let size = self.final_layout().size;
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let border = styles.get_border();
        let corner = |radius: &BorderCornerRadius| Vec2 { x: resolve_lp(&radius.0.width.0, width), y: resolve_lp(&radius.0.height.0, height) };
        NonUniformRoundedRect::new(Rect::new(0.0, 0.0, width, height), NonUniformRoundedRectRadii {
            top_left: corner(&border.border_top_left_radius),
            top_right: corner(&border.border_top_right_radius),
            bottom_right: corner(&border.border_bottom_right_radius),
            bottom_left: corner(&border.border_bottom_left_radius),
        })
        .scale_overlapping_radii()
    }

    /// Whether a point of this box lies within its round corners.
    pub(crate) fn is_within_corners(&self, x: f32, y: f32) -> bool {
        let Some(styles) = self.primary_styles() else { return true };
        if !has_round_corners(&styles) {
            return true;
        }
        has_pixel(&self.border_shape(&styles), x, y)
    }

    /// Whether what this box holds shows at a point, which is given from the corner of its border box.
    pub(crate) fn shows_inside(&self, x: f32, y: f32) -> bool {
        let axes = self.clipped_axes();
        if !axes.x && !axes.y {
            return true;
        }
        let (size, border) = (self.final_layout().size, self.final_layout().border);
        if axes.x && (x < border.left || x > size.width - border.right) || axes.y && (y < border.top || y > size.height - border.bottom) {
            return false;
        }
        let Some(styles) = self.primary_styles() else { return true };
        if !axes.x || !axes.y || !has_round_corners(&styles) {
            return true;
        }
        let outer = self.border_shape(&styles);
        let less = |radius: Vec2, x: f32, y: f32| Vec2 { x: (radius.x - f64::from(x)).max(0.0), y: (radius.y - f64::from(y)).max(0.0) };
        let inner = NonUniformRoundedRect::new(
            Rect::new(border.left.into(), border.top.into(), (size.width - border.right).into(), (size.height - border.bottom).into()),
            NonUniformRoundedRectRadii {
                top_left: less(outer.radii.top_left, border.left, border.top),
                top_right: less(outer.radii.top_right, border.right, border.top),
                bottom_right: less(outer.radii.bottom_right, border.right, border.bottom),
                bottom_left: less(outer.radii.bottom_left, border.left, border.bottom),
            },
        );
        has_pixel(&inner, x, y)
    }

    /// Whether a `clip-path` or a `clip` leaves a point of this box out.
    pub(crate) fn is_cut_off(&self, x: f32, y: f32) -> bool {
        let Some(styles) = self.primary_styles() else { return false };
        let at = Point::new(x.into(), y.into());
        css_clip(&styles, self.final_layout().size.map(f64::from)).is_some_and(|rect| !rect.contains(at))
            || !matches!(styles.get_clip_path(), ClipPath::None) && {
                let layout = self.final_layout();
                let inside = |by: taffy::Rect<f32>| Rect::new(by.left.into(), by.top.into(), (layout.size.width - by.right).into(), (layout.size.height - by.bottom).into());
                clip_path_shape(&styles, [inside(taffy::Rect::zero()), inside(layout.border), inside(layout.border + layout.padding)]).is_some_and(|shape| shape.winding(at) == 0)
            }
    }
}

/// The boxes around `id`, up to `top`, that cut it off without being the stacking context it is painted in,
/// the outermost first, each with its place from the border box of `top`.
pub fn clips_between(tree: &NodeTree, top: NodeId, id: NodeId) -> Vec<(NodeId, crate::Point<f32>)> {
    let mut found: Vec<(NodeId, crate::Point<f32>)> = Vec::new();
    let mut up = tree.get(id).and_then(Node::containing_block);
    while let Some(node) = up.filter(|one| *one != top).and_then(|one| tree.get(one)) {
        let axes = node.clipped_axes();
        if axes.x || axes.y {
            let place = super::paint_tree::hoisted_child_position(tree, top, node.id);
            let at = node.final_layout().location;
            found.push((node.id, crate::Point { x: place.x + at.x, y: place.y + at.y }));
        }
        up = node.containing_block();
    }
    // A box that `top` holds in the tree alone is cut off by nothing in between.
    if up.is_none() {
        return Vec::new();
    }
    found.reverse();
    found
}

/// Whether the pixel at a point touches a shape, as no round corner goes through the middle of one.
fn has_pixel(shape: &NonUniformRoundedRect, x: f32, y: f32) -> bool {
    let (rect, radii, x, y) = (shape.rect, shape.radii, f64::from(x), f64::from(y));
    let corners = [
        (radii.top_left, rect.x0, rect.y0, 1.0, 1.0),
        (radii.top_right, rect.x1, rect.y0, -1.0, 1.0),
        (radii.bottom_right, rect.x1, rect.y1, -1.0, -1.0),
        (radii.bottom_left, rect.x0, rect.y1, 1.0, -1.0),
    ];
    corners.iter().all(|(radius, left, top, to_x, to_y)| {
        let (middle_x, middle_y) = (left + radius.x * to_x, top + radius.y * to_y);
        // How far the nearest point of the pixel lies from the middle of the corner's ellipse, toward the corner.
        let far_x = if *to_x > 0.0 { middle_x - (x + 1.0) } else { x - middle_x };
        let far_y = if *to_y > 0.0 { middle_y - (y + 1.0) } else { y - middle_y };
        far_x <= 0.0 || far_y <= 0.0 || (far_x / radius.x).powi(2) + (far_y / radius.y).powi(2) <= 1.0
    })
}

fn has_round_corners(styles: &ComputedValues) -> bool {
    let border = styles.get_border();
    [&border.border_top_left_radius, &border.border_top_right_radius, &border.border_bottom_right_radius, &border.border_bottom_left_radius]
        .iter()
        .any(|radius| radius.0.width.0.to_length().is_none_or(|one| one.px() > 0.0) && radius.0.height.0.to_length().is_none_or(|one| one.px() > 0.0))
}

/// The rectangle of the `clip` property of a box out of flow, in CSS pixels from its border box.
pub fn css_clip(styles: &ComputedValues, size: taffy::Size<f64>) -> Option<Rect> {
    use style::computed_values::position::T as Position;
    use style::values::computed::LengthOrAuto;
    use style::values::generics::ClipRectOrAuto;

    if !matches!(styles.get_box().position, Position::Absolute | Position::Fixed) {
        return None;
    }
    let ClipRectOrAuto::Rect(rect) = &styles.get_effects().clip else { return None };
    let resolve = |one: &LengthOrAuto, auto: f64| match one {
        LengthOrAuto::Auto => auto,
        LengthOrAuto::LengthPercentage(length) => length.px() as f64,
    };
    let (x0, y0) = (resolve(&rect.left, 0.0), resolve(&rect.top, 0.0));
    Some(Rect::new(x0, y0, resolve(&rect.right, size.width).max(x0), resolve(&rect.bottom, size.height).max(y0)))
}

/// The shape of a `clip-path`, in CSS pixels from the border box. `boxes` are the border, the padding and the content box.
pub fn clip_path_shape(styles: &ComputedValues, boxes: [Rect; 3]) -> Option<BezPath> {
    let reference = |kind: &ShapeGeometryBox| {
        ReferenceBox::from(match kind {
            ShapeGeometryBox::ShapeBox(ShapeBox::PaddingBox) => boxes[1],
            ShapeGeometryBox::FillBox | ShapeGeometryBox::ShapeBox(ShapeBox::ContentBox) => boxes[2],
            _ => boxes[0],
        })
    };
    match styles.get_clip_path() {
        ClipPath::None | ClipPath::Url(_) => None,
        ClipPath::Shape(shape, kind) => basic_shape_to_path(shape, reference(kind)),
        ClipPath::Box(kind) => Some(Rect::from(reference(kind)).into_path(0.1)),
    }
}

/// Convert a CSS basic-shape to a kurbo BezPath
fn basic_shape_to_path(
    shape: &BasicShape,
    reference_box: ReferenceBox,
) -> Option<BezPath> {
    let w = reference_box.width;
    let h = reference_box.height;
    let ox = reference_box.x;
    let oy = reference_box.y;

    match shape {
        GenericBasicShape::Circle(circle) => {
            let (cx, cy) = resolve_position(&circle.position, w, h, ox, oy);
            let r = resolve_shape_radius(&circle.radius, w, h, cx - ox, cy - oy);
            Some(Circle::new(Point::new(cx, cy), r).into_path(0.1))
        }
        GenericBasicShape::Ellipse(ellipse) => {
            let (cx, cy) = resolve_position(&ellipse.position, w, h, ox, oy);
            let rx = resolve_shape_radius(&ellipse.semiaxis_x, w, h, cx - ox, cy - oy);
            let ry = resolve_shape_radius(&ellipse.semiaxis_y, h, w, cy - oy, cx - ox);
            Some(Ellipse::new(Point::new(cx, cy), (rx, ry), 0.0).into_path(0.1))
        }
        GenericBasicShape::Polygon(polygon) => {
            let mut path = BezPath::new();
            let _fill = &polygon.fill;
            let coords = &polygon.coordinates;

            if coords.is_empty() {
                return None;
            }

            for (i, coord) in coords.iter().enumerate() {
                let x = ox + resolve_lp(&coord.0, w);
                let y = oy + resolve_lp(&coord.1, h);
                if i == 0 {
                    path.move_to(Point::new(x, y));
                } else {
                    path.line_to(Point::new(x, y));
                }
            }
            path.close_path();

            Some(path)
        }
        GenericBasicShape::Rect(inset_rect) => {
            // inset() function: inset(top right bottom left round border-radius)
            let top = resolve_lp(&inset_rect.rect.0, h);
            let right = resolve_lp(&inset_rect.rect.1, w);
            let bottom = resolve_lp(&inset_rect.rect.2, h);
            let left = resolve_lp(&inset_rect.rect.3, w);

            let x0 = ox + left;
            let y0 = oy + top;
            // Insets that meet or cross leave an empty region, which hides the
            // element. The clamp keeps the rect empty instead of inverted.
            let x1 = (ox + w - right).max(x0);
            let y1 = (oy + h - bottom).max(y0);

            let rect = Rect::new(x0, y0, x1, y1);
            let radii = resolve_border_radius(&inset_rect.round, w, h);
            let shape = NonUniformRoundedRect::new(rect, radii).scale_overlapping_radii();
            Some(shape.into_path(0.1))
        }
        GenericBasicShape::PathOrShape(path_or_shape) => match path_or_shape {
            GenericPathOrShapeFunction::Path(path) => svg_path_to_bezpath(
                path.commands(),
                |v| *v as f64,
                |v| *v as f64,
                |v| *v as f64,
            )
            .map(|mut p| {
                p.apply_affine(kurbo::Affine::translate((ox, oy)));
                p
            }),
            GenericPathOrShapeFunction::Shape(shape) => svg_path_to_bezpath(
                &shape.commands,
                move |v: &LengthPercentage| {
                    v.resolve(CSSPixelLength::new(w as f32)).px() as f64
                },
                move |v: &LengthPercentage| {
                    v.resolve(CSSPixelLength::new(h as f32)).px() as f64
                },
                move |v: &Angle| v.degrees() as f64,
            )
            .map(|mut p| {
                p.apply_affine(kurbo::Affine::translate((ox, oy)));
                p
            }),
        },
    }
}

/// A resolved reference box in scaled pixel coordinates
#[derive(Clone, Copy)]
struct ReferenceBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl From<Rect> for ReferenceBox {
    fn from(rect: Rect) -> Self {
        Self { x: rect.x0, y: rect.y0, width: rect.width(), height: rect.height() }
    }
}

impl From<ReferenceBox> for kurbo::Rect {
    fn from(reference_box: ReferenceBox) -> Self {
        kurbo::Rect::new(
            reference_box.x,
            reference_box.y,
            reference_box.x + reference_box.width,
            reference_box.y + reference_box.height,
        )
    }
}

/// Resolve a LengthPercentage value against a basis length (already scaled)
fn resolve_lp(lp: &LengthPercentage, basis: f64) -> f64 {
    let basis_css = CSSPixelLength::new(basis as f32);
    lp.resolve(basis_css).px() as f64
}

/// Resolve a position (or auto => center) to absolute coordinates
fn resolve_position(
    position: &GenericPositionOrAuto<style::values::computed::Position>,
    w: f64,
    h: f64,
    ox: f64,
    oy: f64,
) -> (f64, f64) {
    match position {
        GenericPositionOrAuto::Auto => (ox + w / 2.0, oy + h / 2.0),
        GenericPositionOrAuto::Position(pos) => {
            let x = ox + resolve_lp(&pos.horizontal, w);
            let y = oy + resolve_lp(&pos.vertical, h);
            (x, y)
        }
    }
}

/// Resolve the radii of an `inset()`'s `round` against the reference box (not the inset rect)
fn resolve_border_radius(radius: &BorderRadius, w: f64, h: f64) -> NonUniformRoundedRectRadii {
    let resolve_corner = |corner: &BorderCornerRadius| Vec2 {
        x: resolve_lp(&corner.0.width.0, w),
        y: resolve_lp(&corner.0.height.0, h),
    };
    NonUniformRoundedRectRadii {
        top_left: resolve_corner(&radius.top_left),
        top_right: resolve_corner(&radius.top_right),
        bottom_right: resolve_corner(&radius.bottom_right),
        bottom_left: resolve_corner(&radius.bottom_left),
    }
}

/// Resolve a shape radius keyword or length value
fn resolve_shape_radius(
    radius: &GenericShapeRadius<LengthPercentage>,
    primary_size: f64,
    secondary_size: f64,
    center_offset_primary: f64,
    center_offset_secondary: f64,
) -> f64 {
    match radius {
        GenericShapeRadius::Length(lp) => resolve_lp(&lp.0, primary_size),
        GenericShapeRadius::ClosestSide => center_offset_primary
            .min(primary_size - center_offset_primary)
            .min(center_offset_secondary)
            .min(secondary_size - center_offset_secondary)
            .max(0.0),
        GenericShapeRadius::FarthestSide => center_offset_primary
            .max(primary_size - center_offset_primary)
            .max(center_offset_secondary)
            .max(secondary_size - center_offset_secondary),

        GenericShapeRadius::FarthestCorner => {
            let dp = center_offset_primary.max(primary_size - center_offset_primary);
            let ds = center_offset_secondary.max(secondary_size - center_offset_secondary);
            dp.hypot(ds)
        }
        GenericShapeRadius::ClosestCorner => {
            let dp = center_offset_primary
                .min(primary_size - center_offset_primary)
                .max(0.0);
            let ds = center_offset_secondary
                .min(secondary_size - center_offset_secondary)
                .max(0.0);
            dp.hypot(ds)
        }
    }
}

type GenericPathCommand<Angle, N> = GenericShapeCommand<Angle, N, GenericPosition<N, N>, N>;

/// Convert an SVG path() to a kurbo BezPath.
/// The returned path is in the path's own coordinate system (origin at 0,0).
/// The caller is responsible for translating it to the reference box origin.
fn svg_path_to_bezpath<Angle: Copy, N>(
    commands: &[GenericPathCommand<Angle, N>],
    resolve_x: impl Fn(&N) -> f64,
    resolve_y: impl Fn(&N) -> f64,
    resolve_angle: impl Fn(&Angle) -> f64,
) -> Option<BezPath> {
    if commands.is_empty() {
        return None;
    }

    let mut bez = BezPath::new();
    let mut cur = Point::ZERO;
    let mut subpath_start = cur;
    // Tracks the last control point for smooth continuation.
    let mut last_control: Option<Point> = None;

    for cmd in commands {
        match &cmd {
            GenericShapeCommand::Close => {
                bez.close_path();
                cur = subpath_start;
                last_control = None;
            }
            GenericShapeCommand::Move { point } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                bez.move_to(p);
                cur = p;
                subpath_start = p;
                last_control = None;
            }
            GenericShapeCommand::Line { point } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                bez.line_to(p);
                cur = p;
                last_control = None;
            }
            GenericShapeCommand::HLine { x } => {
                cur.x = resolve_axis_endpoint(x, cur.x, &resolve_x);
                bez.line_to(cur);
                last_control = None;
            }
            GenericShapeCommand::VLine { y } => {
                cur.y = resolve_axis_endpoint(y, cur.y, &resolve_y);
                bez.line_to(cur);
                last_control = None;
            }
            GenericShapeCommand::CubicCurve {
                point,
                control1,
                control2,
            } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c1 = resolve_control_point(control1, cur, p, &resolve_x, &resolve_y);
                let c2 = resolve_control_point(control2, cur, p, &resolve_x, &resolve_y);
                bez.curve_to(c1, c2, p);
                last_control = Some(c2);
                cur = p;
            }
            GenericShapeCommand::QuadCurve { point, control1 } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c1 = resolve_control_point(control1, cur, p, &resolve_x, &resolve_y);
                bez.quad_to(c1, p);
                last_control = Some(c1);
                cur = p;
            }
            GenericShapeCommand::SmoothCubic { point, control2 } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c2 = resolve_control_point(control2, cur, p, &resolve_x, &resolve_y);
                let c1 = reflect_point(last_control, cur);
                bez.curve_to(c1, c2, p);
                last_control = Some(c2);
                cur = p;
            }
            GenericShapeCommand::SmoothQuad { point } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c1 = reflect_point(last_control, cur);
                bez.quad_to(c1, p);
                last_control = Some(c1);
                cur = p;
            }
            GenericShapeCommand::Arc {
                point,
                radii,
                arc_sweep,
                arc_size,
                rotate,
            } => {
                // SVG arc commands are complex; approximate as a line for now
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let svg_arc = SvgArc {
                    from: cur,
                    to: p,
                    radii: Vec2 {
                        x: resolve_x(&radii.rx),
                        y: resolve_y(radii.ry.as_ref().unwrap_or(&radii.rx)),
                    },
                    x_rotation: resolve_angle(rotate),
                    large_arc: match arc_size {
                        ArcSize::Large => true,
                        ArcSize::Small => false,
                    },
                    // TODO: check mapping is correct
                    sweep: match arc_sweep {
                        ArcSweep::Ccw => true,
                        ArcSweep::Cw => false,
                    },
                };
                let arc = kurbo::Arc::from_svg_arc(&svg_arc)?;
                for el in arc.append_iter(0.1) {
                    bez.push(el);
                }
                last_control = None;
                cur = p;
            }
        }
    }

    Some(bez)
}

/// Resolve a CommandEndPoint to an absolute Point.
/// `ToPosition` is absolute; `ByCoordinate` is relative to `cur`.
fn resolve_endpoint<N>(
    endpoint: &CommandEndPoint<GenericPosition<N, N>, N>,
    cur: Point,
    resolve_x: impl Fn(&N) -> f64,
    resolve_y: impl Fn(&N) -> f64,
) -> Point {
    match endpoint {
        CommandEndPoint::ToPosition(pos) => {
            Point::new(resolve_x(&pos.horizontal), resolve_y(&pos.vertical))
        }
        CommandEndPoint::ByCoordinate(coord) => {
            Point::new(cur.x + resolve_x(&coord.x), cur.y + resolve_y(&coord.y))
        }
    }
}

/// Resolve a ControlPoint to an absolute Point.
/// - `Absolute`: uses the position directly.
/// - `Relative`: the coordinate pair is offset from a base point determined by `ControlReference`:
///   - `Start` (default): relative to the command's starting point (`cur`).
///   - `End`: relative to the command's end point (`end`).
///   - `Origin`: relative to the reference box origin (0,0 in path coordinates).
fn resolve_control_point<N>(
    control_point: &ControlPoint<GenericPosition<N, N>, N>,
    cur: Point,
    end: Point,
    resolve_x: impl Fn(&N) -> f64,
    resolve_y: impl Fn(&N) -> f64,
) -> Point {
    match control_point {
        ControlPoint::Absolute(pos) => {
            Point::new(resolve_x(&pos.horizontal), resolve_y(&pos.vertical))
        }
        ControlPoint::Relative(rel) => {
            let base = match rel.reference {
                ControlReference::Start => cur,
                ControlReference::End => end,
                ControlReference::Origin => Point::ZERO,
            };
            Point::new(
                base.x + resolve_x(&rel.coord.x),
                base.y + resolve_y(&rel.coord.y),
            )
        }
    }
}

/// Reflect a previous control point around the current point.
/// If there is no previous control point (previous command wasn't the matching curve type),
/// returns the current point itself.
fn reflect_point(last_control: Option<Point>, cur: Point) -> Point {
    match last_control {
        Some(ctrl) => Point::new(2.0 * cur.x - ctrl.x, 2.0 * cur.y - ctrl.y),
        None => cur,
    }
}

/// Resolve an AxisEndPoint to an absolute value.
/// `ToPosition` is absolute; `ByCoordinate` is relative to `cur_val`.
fn resolve_axis_endpoint<N>(
    endpoint: &AxisEndPoint<N, N>,
    cur_val: f64,
    resolve: impl Fn(&N) -> f64,
) -> f64 {
    match endpoint {
        AxisEndPoint::ToPosition(pos) => resolve(pos),
        AxisEndPoint::ByCoordinate(val) => cur_val + resolve(val),
    }
}
