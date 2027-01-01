//! Where the shapes of an inline SVG lie, by the numbers their elements carry.

use kurbo::{Affine, BezPath, Circle, Ellipse, Line, ParamCurve, ParamCurveArclen, PathEl, Rect, RoundedRect, Shape, Vec2};

use crate::document::BoundingRect;
use crate::{BaseDocument, Node, NodeId};

/// How close a length along a path comes to the real one.
const NEAR: f64 = 1e-3;

fn given<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.element_data()?.attrs().iter().find(|one| &*one.name.local == name).map(|one| &*one.value)
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(|letter: char| letter.is_whitespace() || letter == ',').filter_map(|one| one.parse().ok()).collect()
}

fn number(node: &Node, name: &str) -> f64 {
    given(node, name).and_then(|text| text.trim().trim_end_matches("px").parse().ok()).unwrap_or(0.0)
}

fn name(node: &Node) -> &str {
    node.element_data().map_or("", |element| &*element.name.local)
}

fn is_svg(node: &Node) -> bool {
    node.element_data().is_some_and(|element| element.name.ns == markup5ever::ns!(svg))
}

/// The matrix of a `transform` attribute.
fn transform(text: &str) -> Affine {
    let mut all = Affine::IDENTITY;
    for step in text.split(')') {
        let Some((kind, values)) = step.split_once('(') else { continue };
        let values = numbers(values);
        let at = |place: usize| values.get(place).copied();
        let (first, second) = (at(0).unwrap_or(0.0), at(1));
        all *= match kind.trim_matches(|letter: char| letter.is_whitespace() || letter == ',') {
            "translate" => Affine::translate((first, second.unwrap_or(0.0))),
            "scale" => Affine::scale_non_uniform(first, second.unwrap_or(first)),
            "rotate" => Affine::rotate_about(first.to_radians(), (second.unwrap_or(0.0), at(2).unwrap_or(0.0))),
            "skewX" => Affine::skew(first.to_radians().tan(), 0.0),
            "skewY" => Affine::skew(0.0, first.to_radians().tan()),
            "matrix" => values.try_into().map_or(Affine::IDENTITY, Affine::new),
            _ => Affine::IDENTITY,
        };
    }
    all
}

fn outline(node: &Node) -> Option<BezPath> {
    let of = |key| number(node, key);
    Some(match name(node) {
        "rect" => {
            let round = if given(node, "rx").is_some() { of("rx") } else { of("ry") };
            let shape = Rect::new(of("x"), of("y"), of("x") + of("width"), of("y") + of("height"));
            if round > 0.0 { RoundedRect::from_rect(shape, round).to_path(NEAR) } else { shape.to_path(NEAR) }
        }
        "circle" => Circle::new((of("cx"), of("cy")), of("r")).to_path(NEAR),
        "ellipse" => Ellipse::new((of("cx"), of("cy")), (of("rx"), of("ry")), 0.0).to_path(NEAR),
        "line" => Line::new((of("x1"), of("y1")), (of("x2"), of("y2"))).to_path(NEAR),
        "path" => BezPath::from_svg(given(node, "d")?).ok()?,
        kind @ ("polygon" | "polyline") => {
            let mut path = BezPath::new();
            for point in numbers(given(node, "points")?).chunks_exact(2) {
                let to = (point[0], point[1]);
                path.push(if path.elements().is_empty() { PathEl::MoveTo(to.into()) } else { PathEl::LineTo(to.into()) });
            }
            if kind == "polygon" && !path.elements().is_empty() {
                path.close_path();
            }
            path
        }
        _ => return None,
    })
}

impl BaseDocument {
    /// What an element of an SVG covers, in its own units, and without its stroke.
    pub fn shape_box(&self, id: NodeId) -> Option<Rect> {
        self.covered(self.get_node(id).filter(|node| is_svg(node))?)
    }

    fn covered(&self, node: &Node) -> Option<Rect> {
        if let Some(path) = outline(node) {
            return Some(path.bounding_box());
        }
        match name(node) {
            "g" | "svg" | "a" | "switch" => {
                let parts = node.children.iter().filter_map(|id| {
                    let part = self.get_node(*id)?;
                    let covered = self.covered(part)?;
                    Some(given(part, "transform").map_or(covered, |text| transform(text).transform_rect_bbox(covered)))
                });
                Some(parts.reduce(|one, other| one.union(other)).unwrap_or(Rect::ZERO))
            }
            "image" | "foreignObject" => {
                let (x, y) = (number(node, "x"), number(node, "y"));
                Some(Rect::new(x, y, x + number(node, "width"), y + number(node, "height")))
            }
            _ => None,
        }
    }

    /// What takes a point from an element's units to the window.
    pub fn shape_to_window(&self, id: NodeId) -> Option<Affine> {
        let (from, all) = self.shape_matrix(id)?;
        Some(self.transform_to_window(id).unwrap_or(Affine::IDENTITY) * Affine::translate(from) * all)
    }

    /// Where the content of an element's SVG starts in the window, and what takes a point from the element's units to it.
    pub fn shape_matrix(&self, id: NodeId) -> Option<(Vec2, Affine)> {
        let mut all = Affine::IDENTITY;
        let mut node = self.get_node(id).filter(|node| is_svg(node))?;
        loop {
            if name(node) == "svg" && !node.parent.and_then(|id| self.get_node(id)).is_some_and(is_svg) {
                let inset = node.unrounded_layout();
                let (x, y) = self.window_position(node);
                let (left, top) = (f64::from(inset.border.left + inset.padding.left), f64::from(inset.border.top + inset.padding.top));
                let room = inset.content_box_size();
                let (width, height) = (f64::from(room.width), f64::from(room.height));
                let origin = Vec2::new(x + left, y + top);
                let view = given(node, "viewBox").map(numbers).filter(|view| view.len() == 4 && view[2] > 0.0 && view[3] > 0.0);
                let Some(view) = view else { return Some((origin, all)) };
                let fit = given(node, "preserveAspectRatio").unwrap_or("xMidYMid");
                let (across, down) = (width / view[2], height / view[3]);
                let (across, down) = match fit {
                    _ if fit.contains("none") => (across, down),
                    _ if fit.contains("slice") => (across.max(down), across.max(down)),
                    _ => (across.min(down), across.min(down)),
                };
                let place = |low: &str, high: &str, left: f64| {
                    if fit.contains(low) { 0.0 } else if fit.contains(high) { left } else { left / 2.0 }
                };
                let moved = Vec2::new(place("xMin", "xMax", width - view[2] * across), place("YMin", "YMax", height - view[3] * down));
                let fitted = Affine::translate(moved) * Affine::scale_non_uniform(across, down);
                return Some((origin, fitted * Affine::translate((-view[0], -view[1])) * all));
            }
            if let Some(text) = given(node, "transform") {
                all = transform(text) * all;
            }
            node = self.get_node(node.parent?)?;
        }
    }

    /// Where a shape is seen in the window.
    pub(crate) fn shape_in_window(&self, node: &Node) -> Option<BoundingRect> {
        if !is_svg(node) || (name(node) == "svg" && !node.parent.and_then(|id| self.get_node(id)).is_some_and(is_svg)) {
            return None;
        }
        let seen = self.shape_to_window(node.id)?.transform_rect_bbox(self.covered(node)?);
        Some(BoundingRect { x: seen.x0, y: seen.y0, width: seen.width(), height: seen.height() })
    }

    /// The length of a shape's outline, and the point `along` it.
    pub fn shape_length(&self, id: NodeId, along: f64) -> Option<(f64, kurbo::Point)> {
        let path = outline(self.get_node(id)?)?;
        let (mut length, mut point) = (0.0, kurbo::Point::ZERO);
        for (place, part) in path.segments().enumerate() {
            let long = part.arclen(NEAR);
            if along >= length || place == 0 {
                point = part.eval(if along >= length + long { 1.0 } else { part.inv_arclen((along - length).max(0.0), NEAR) });
            }
            length += long;
        }
        Some((length, point))
    }
}
