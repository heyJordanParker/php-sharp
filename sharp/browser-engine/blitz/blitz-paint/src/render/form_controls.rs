//! Form controls as Chrome draws them on Linux, unless the page gives them a border or a background of its own.

use anyrender::{AntiAliasing, PaintScene};
use blitz_dom::CopyStyleGetters;
use blitz_dom::local_name;
use kurbo::{Affine, BezPath, Cap, Circle, Join, Point, Rect, RoundedRect, Shape, Stroke};
use peniko::Fill;
use style::values::computed::BorderStyle;

use super::ElementCx;
use crate::color::{Color, ToColorColor as _};

/// The colors of controls in a light or a dark page.
struct Theme {
    line: Color,
    button: Color,
    button_line: Color,
    field: Color,
    accent: Color,
    /// What stands on the accent.
    mark: Color,
    /// The empty part of a slider or a progress.
    track: Color,
    track_line: Color,
}

const fn gray(value: u8) -> Color {
    Color::from_rgb8(value, value, value)
}

const LIGHT: Theme = Theme {
    line: gray(118),
    button: gray(239),
    button_line: gray(118),
    field: gray(255),
    accent: Color::from_rgb8(0, 117, 255),
    mark: gray(255),
    track: gray(239),
    track_line: gray(178),
};
const DARK: Theme = Theme {
    line: gray(133),
    button: gray(107),
    button_line: gray(107),
    field: gray(59),
    accent: Color::from_rgb8(153, 200, 255),
    mark: gray(59),
    track: gray(59),
    track_line: gray(133),
};
const LINE_OFF: Color = Color::from_rgba8(118, 118, 118, 77);
const ACCENT_OFF: Color = Color::from_rgba8(118, 118, 118, 77);
const METER: Color = Color::from_rgb8(16, 124, 16);

#[derive(Clone, Copy, PartialEq)]
enum Box {
    Button,
    Field,
    List,
}

impl ElementCx<'_, '_> {
    fn theme(&self) -> &'static Theme {
        if self.node.is_in_dark() { &DARK } else { &LIGHT }
    }

    fn is_off(&self) -> bool {
        self.node.is_off()
    }

    fn kind(&self) -> &str {
        self.element.attr(local_name!("type")).unwrap_or("text")
    }

    /// The box the browser draws for a control, when the page left its border and its background alone.
    fn native_box(&self) -> Option<Box> {
        let name = &self.element.name.local;
        let (shape, style, width) = match *name {
            local_name!("button") => (Box::Button, BorderStyle::Outset, 2.0),
            local_name!("textarea") => (Box::Field, BorderStyle::Solid, 1.0),
            local_name!("select") => (if self.is_list() { Box::List } else { Box::Field }, BorderStyle::Solid, 1.0),
            local_name!("input") => match self.kind() {
                "submit" | "reset" | "button" => (Box::Button, BorderStyle::Outset, 2.0),
                "color" => (Box::Button, BorderStyle::Solid, 1.0),
                "checkbox" | "radio" | "range" | "file" | "image" | "hidden" => return None,
                _ => (Box::Field, BorderStyle::Inset, 2.0),
            },
            _ => return None,
        };
        if self.style.get_box().appearance == style::values::specified::Appearance::None {
            return None;
        }
        let border = self.style.get_border();
        let is_ours = [border.border_top_style, border.border_right_style, border.border_bottom_style, border.border_left_style]
            .iter()
            .all(|side| *side == style)
            && border.border_top_width.0.to_f64_px() == width
            && border.border_left_width.0.to_f64_px() == width
            && border.border_top_left_radius.0.width.0.to_length().is_some_and(|radius| radius.px() == 0.0);
        let [red, green, blue, _] = self.style.get_background().background_color.resolve_to_absolute(&self.style.clone_color()).as_srgb_color().to_rgba8().to_u8_array();
        let has_own_color = ![[239; 3], [255; 3], [107; 3], [59; 3], [19, 1, 1]].contains(&[red, green, blue]);
        let has_image = self.style.get_background().background_image.0.iter().any(|image| !matches!(image, style::values::generics::image::GenericImage::None));
        (is_ours && !has_own_color && !has_image).then_some(shape)
    }

    fn is_list(&self) -> bool {
        let size = self.element.attr(local_name!("size")).and_then(|size| size.parse::<u32>().ok());
        size.map_or(self.element.has_attr(local_name!("multiple")), |size| size > 1)
    }

    /// Draws the box of a control, and says whether it did.
    pub(super) fn draw_native_box(&self, scene: &mut impl PaintScene) -> bool {
        let Some(shape) = self.native_box() else { return false };
        let theme = self.theme();
        let (fill, line) = if shape == Box::Button { (theme.button, theme.button_line) } else { (theme.field, theme.line) };
        let is_select = self.element.name.local == local_name!("select");
        let (fill, line) = match self.is_off() {
            true if is_select => (fill, LINE_OFF),
            true if shape == Box::Field || !self.node.is_in_dark() => (if self.node.is_in_dark() { fill } else { gray(239) }.multiply_alpha(0.3), LINE_OFF),
            true => (Color::from_rgba8(19, 1, 1, 77), LINE_OFF),
            false => (fill, line),
        };
        let size = self.frame.border_box.size();
        self.boxed(scene, Rect::from_origin_size(Point::ZERO, size * (1.0 / self.scale)), 2.0, fill, line);
        true
    }

    fn page(&self) -> Affine {
        self.transform * Affine::scale(self.scale)
    }

    fn boxed(&self, scene: &mut impl PaintScene, at: Rect, round: f64, fill: Color, line: Color) {
        let shape = RoundedRect::from_rect(at.inset(-0.5), round);
        scene.fill(Fill::NonZero, self.page(), fill, None, &shape, AntiAliasing::Enabled);
        scene.stroke(&Stroke::new(1.0), self.page(), line, None, &shape, AntiAliasing::Enabled);
    }

    fn filled(&self, scene: &mut impl PaintScene, color: Color, shape: &impl Shape) {
        scene.fill(Fill::NonZero, self.page(), color, None, shape, AntiAliasing::Enabled);
    }

    fn accent(&self) -> Color {
        use style::values::generics::color::GenericColorOrAuto;
        match self.style.get_inherited_ui().accent_color.clone() {
            _ if self.is_off() => ACCENT_OFF,
            GenericColorOrAuto::Color(color) => color.resolve_to_absolute(&self.style.clone_color()).as_srgb_color(),
            GenericColorOrAuto::Auto => self.theme().accent,
        }
    }

    /// Draws what a control shows beside its text. `pos` is where its content starts.
    pub(super) fn draw_control(&self, scene: &mut impl PaintScene, pos: Point) {
        let size = self.node.final_layout().size;
        let all = Rect::new(0.0, 0.0, f64::from(size.width), f64::from(size.height));
        let is_native = self.style.get_box().appearance != style::values::specified::Appearance::None;
        match self.element.name.local {
            local_name!("progress") | local_name!("meter") => self.draw_amount(scene, all),
            local_name!("select") if is_native && !self.is_list() => {
                let (x, y) = (all.x1 - 10.0, all.center().y);
                let mut arrow = BezPath::new();
                arrow.move_to((x - 4.0, y - 2.0));
                arrow.line_to((x, y + 2.0));
                arrow.line_to((x + 4.0, y - 2.0));
                scene.stroke(&Stroke::new(2.0), self.page(), self.style.clone_color().as_srgb_color(), None, &arrow, AntiAliasing::Enabled);
            }
            local_name!("input") if is_native => match self.kind() {
                "checkbox" => self.draw_checkbox(scene, all),
                "radio" => self.draw_radio(scene, all),
                "range" => self.draw_amount(scene, all),
                "color" => {
                    let value = self.context.dom.held_text(self.node.id).or_else(|| self.element.attr(local_name!("value"))).unwrap_or("#000000");
                    let number = u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0);
                    let [_, red, green, blue] = number.to_be_bytes();
                    let swatch = Rect::new(pos.x + 2.0, pos.y + 4.0, all.x1 - pos.x - 2.0, all.y1 - pos.y - 4.0);
                    self.filled(scene, gray(119), &swatch);
                    self.filled(scene, Color::from_rgb8(red, green, blue), &swatch.inset(-1.0));
                }
                "file" => self.boxed(scene, Rect::new(pos.x, pos.y, pos.x + self.file_button(), all.y1), 2.0, self.theme().button, self.theme().button_line),
                "date" | "datetime-local" | "month" | "week" => self.draw_calendar(scene, all),
                _ => {}
            },
            _ => {}
        }
    }

    /// How wide the button of a file field is.
    pub(super) fn file_button(&self) -> f64 {
        self.context.dom.held_button(self.node.id).map_or(0.0, |text| f64::from(text.full_width() / text.scale()).ceil() + 16.0)
    }

    pub(super) fn is_date(&self) -> bool {
        self.element.name.local == local_name!("input") && matches!(self.kind(), "date" | "time" | "datetime-local" | "month" | "week")
    }

    fn draw_calendar(&self, scene: &mut impl PaintScene, all: Rect) {
        let color = self.style.clone_color().as_srgb_color();
        let at = Point::new(all.x1 - 17.0, all.center().y - 7.0);
        scene.stroke(&Stroke::new(1.0), self.page(), color, None, &Rect::new(at.x + 0.5, at.y + 2.5, at.x + 11.5, at.y + 12.5), AntiAliasing::Enabled);
        self.filled(scene, color, &Rect::new(at.x, at.y + 2.0, at.x + 12.0, at.y + 5.0));
        for x in [2.0, 8.0] {
            self.filled(scene, color, &Rect::new(at.x + x, at.y, at.x + x + 2.0, at.y + 2.0));
        }
    }

    fn draw_checkbox(&self, scene: &mut impl PaintScene, all: Rect) {
        let theme = self.theme();
        let is_unsure = self.node.is_unsure();
        if self.element.checkbox_input_checked() != Some(true) && !is_unsure {
            let (fill, line) = if self.is_off() { (theme.field.multiply_alpha(0.3), LINE_OFF) } else { (theme.field, theme.line) };
            return self.boxed(scene, all, 2.0, fill, line);
        }
        self.filled(scene, self.accent(), &RoundedRect::from_rect(all, 2.0));
        let (width, height) = (all.width(), all.height());
        let mut mark = BezPath::new();
        if is_unsure {
            mark.move_to((width * 2.0 / 13.0, height / 2.0));
            mark.line_to((width * 11.0 / 13.0, height / 2.0));
        } else {
            mark.move_to((width * 0.2, height * 0.5));
            mark.line_to((width * 0.4, height * 0.7));
            mark.line_to((width * 0.8, height * 0.2));
        }
        let pen = Stroke::new(height * 0.16).with_join(Join::Miter).with_caps(Cap::Butt);
        scene.stroke(&pen, self.page(), theme.mark, None, &mark, AntiAliasing::Enabled);
    }

    fn draw_radio(&self, scene: &mut impl PaintScene, all: Rect) {
        let theme = self.theme();
        let is_chosen = self.element.checkbox_input_checked() == Some(true);
        let whole = all.width().min(all.height()) / 2.0;
        let (fill, line) = match (self.is_off(), is_chosen) {
            (true, _) => (theme.field.multiply_alpha(0.3), LINE_OFF),
            (false, true) => (theme.field, self.accent()),
            (false, false) => (theme.field, theme.line),
        };
        let circle = Circle::new(all.center(), whole - 0.5);
        self.filled(scene, fill, &circle);
        scene.stroke(&Stroke::new(1.0), self.page(), line, None, &circle, AntiAliasing::Enabled);
        if is_chosen {
            self.filled(scene, self.accent(), &Circle::new(all.center(), whole * 0.6));
        }
    }

    /// Draws how far a slider, a progress or a meter is.
    fn draw_amount(&self, scene: &mut impl PaintScene, all: Rect) {
        let name = &self.element.name.local;
        let is_slider = *name == local_name!("input");
        let number = |text: Option<&str>| text.and_then(|text| text.trim().parse::<f64>().ok());
        let least = number(self.element.attr(local_name!("min"))).unwrap_or(0.0);
        let most = number(self.element.attr(local_name!("max"))).unwrap_or(if is_slider { 100.0 } else { 1.0 });
        let set = self.context.dom.held_text(self.node.id).or_else(|| self.element.attr(local_name!("value")));
        let value = number(set).unwrap_or(if is_slider { f64::midpoint(least, most) } else { least });
        let part = if most > least { ((value - least) / (most - least)).clamp(0.0, 1.0) } else { 0.0 };
        let (theme, middle) = (self.theme(), all.center().y);
        let track = Rect::new(0.0, middle - 4.0, all.x1, middle + 4.0);
        self.boxed(scene, track, 4.0, theme.track, theme.track_line);
        let knob = 8.0 + (all.x1 - 16.0) * part;
        let end = if is_slider { knob } else { all.x1 * part };
        if end > 0.0 {
            let color = if *name == local_name!("meter") { METER } else { self.accent() };
            // Its start is round as the track is, and its end is cut straight.
            let filled = Rect::new(0.0, track.y0, end, track.y1).to_rounded_rect((4.0, if part >= 1.0 { 4.0 } else { 0.0 }, if part >= 1.0 { 4.0 } else { 0.0 }, 4.0));
            self.filled(scene, color, &filled);
        }
        if is_slider {
            self.filled(scene, self.accent(), &Circle::new((knob, middle), 8.0));
        }
    }
}
