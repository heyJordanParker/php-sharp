//! The sizes of form controls, as Chrome has them. Each number here was read from Chrome 159 on Linux with Liberation fonts.

use markup5ever::local_name;
use parley_web::{CaseTransform, InlineBuilder};
use taffy::{Baselines, LayoutInput, LayoutOutput, RunMode, Size, SizingMode, compute_leaf_layout};

use super::{LayoutPassState, resolve_calc_value};
use crate::node::{ElementData, TextBrush};
use crate::text::parley::stylo_to_parley;
use crate::{BaseDocument, NodeId, NodeTree};

/// What a field reads from its font, for a size of one pixel.
#[derive(Clone, Copy)]
pub(crate) struct FieldFont {
    ascent: f32,
    descent: f32,
    gap: f32,
    /// The mean width of its letters.
    letter: f32,
    /// From the left end of its widest letters to the right end.
    span: f32,
}

impl FieldFont {
    /// Liberation Sans, for a text that no font shows.
    const PLAIN: Self = Self { ascent: 0.905, descent: 0.212, gap: 0.033, letter: 0.5796, span: 1.8457 };

    fn of(data: &[u8], index: u32) -> Option<Self> {
        let font = skrifa::FontRef::from_index(data, index).ok()?;
        let metrics = skrifa::metrics::Metrics::new(&font, skrifa::instance::Size::new(1.0), skrifa::instance::LocationRef::default());
        let bounds = metrics.bounds?;
        Some(Self { ascent: metrics.ascent, descent: -metrics.descent, gap: metrics.leading, letter: metrics.average_width?, span: bounds.x_max - bounds.x_min })
    }

    /// The height of the letters.
    fn letter_line(&self, size: f32) -> f32 {
        (size * self.ascent).round() + (size * self.descent).round()
    }

    /// The height of a line of `line-height: normal`.
    fn normal_line(&self, size: f32) -> f32 {
        (self.letter_line(size) + size * self.gap).round()
    }

    /// The width of a letter, which Chrome rounds up alone.
    fn letter(&self, size: f32) -> f32 {
        let letter = size * self.letter;
        letter.max(letter.round())
    }

    /// The width of a field for so many letters.
    fn field(&self, size: f32, letters: f32) -> f32 {
        ((letters - 1.0) * self.letter(size) + (size * self.span).round() - 0.001).ceil()
    }
}

/// The text a select shows, or a button of an `<input>`.
pub(crate) fn label(document: &BaseDocument, id: NodeId) -> Option<String> {
    let element = document.nodes[id].element_data()?;
    match element.name.local {
        local_name!("select") => {
            if let Some(text) = document.held.texts.get(&id) {
                return Some(text.clone());
            }
            let options = options(&document.nodes, id);
            let chosen = options.iter().find(|option| document.nodes[**option].attr(local_name!("selected")).is_some());
            chosen.or(options.first()).map(|option| option_text(&document.nodes, *option))
        }
        local_name!("input") => {
            let value = document.held_text(id).or_else(|| element.attr(local_name!("value"))).unwrap_or_default();
            match element.attr(local_name!("type"))? {
                "file" => Some(if value.is_empty() { "No file chosen" } else { value }.to_owned()),
                kind @ ("date" | "time" | "datetime-local" | "month" | "week") => Some(date_text(kind, value)),
                _ => button_text(element).map(ToOwned::to_owned),
            }
        }
        _ => None,
    }
}

/// A date as a field shows it in American English, and what it shows while it has none.
fn date_text(kind: &str, value: &str) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let date = |text: &str| match text.split('-').collect::<Vec<_>>()[..] {
        [year, month, day] => format!("{month}/{day}/{year}"),
        _ => "mm/dd/yyyy".to_owned(),
    };
    let time = |text: &str| {
        let Some((hour, minute)) = text.split_once(':').and_then(|(hour, rest)| Some((hour.parse::<u32>().ok()?, rest))) else {
            return "--:-- --".to_owned();
        };
        format!("{:02}:{minute} {}", if hour % 12 == 0 { 12 } else { hour % 12 }, if hour < 12 { "AM" } else { "PM" })
    };
    match kind {
        "date" => date(value),
        "time" => time(value),
        "month" => match value.split_once('-').and_then(|(year, month)| Some((year, MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?))) {
            Some((year, month)) => format!("{month} {year}"),
            None => "--------- ----".to_owned(),
        },
        "week" => value.split_once("-W").map_or_else(|| "Week --, ----".to_owned(), |(year, week)| format!("Week {week}, {year}")),
        _ => {
            let (day, at) = value.split_once('T').unwrap_or_default();
            format!("{}, {}", date(day), time(at))
        }
    }
}

/// The rows that a select with more than one shows, each with whether it is chosen.
pub(crate) fn rows(document: &BaseDocument, id: NodeId) -> Vec<(String, bool)> {
    let Some(element) = document.nodes[id].element_data().filter(|element| element.name.local == local_name!("select")) else { return Vec::new() };
    let size = element.attr(local_name!("size")).and_then(|size: &str| size.trim().parse::<u32>().ok());
    if size.map_or(!element.has_attr(local_name!("multiple")), |size| size < 2) {
        return Vec::new();
    }
    options(&document.nodes, id).into_iter().map(|option| (option_text(&document.nodes, option), document.nodes[option].is_chosen())).collect()
}

/// The height of such a row.
pub(crate) fn row_height(size: f32) -> f32 {
    size * 1.2 + 1.0
}

/// What an empty field says of itself.
pub(crate) fn placeholder(document: &BaseDocument, id: NodeId) -> Option<String> {
    let element = document.nodes[id].element_data()?;
    let input = element.text_input_data().filter(|input| input.editor.raw_text().is_empty());
    input.and_then(|_| element.attr(local_name!("placeholder"))).map(ToOwned::to_owned)
}

fn button_text(element: &ElementData) -> Option<&str> {
    let text = element.attr(local_name!("value"));
    match element.attr(local_name!("type"))? {
        "submit" => Some(text.unwrap_or("Submit")),
        "reset" => Some(text.unwrap_or("Reset")),
        "button" => Some(text.unwrap_or_default()),
        _ => None,
    }
}

fn options(nodes: &NodeTree, id: NodeId) -> Vec<NodeId> {
    let mut all = Vec::new();
    for child in &nodes[id].children {
        match nodes[*child].element_data().map(|element| &element.name.local) {
            Some(name) if *name == local_name!("option") => all.push(*child),
            Some(name) if *name == local_name!("optgroup") => all.extend(options(nodes, *child)),
            _ => {}
        }
    }
    all
}

fn option_text(nodes: &NodeTree, id: NodeId) -> String {
    let given = nodes[id].attr(local_name!("label")).map(ToOwned::to_owned);
    let text = given.unwrap_or_else(|| nodes[id].text_content());
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Shapes a text in the font of an element.
pub(crate) fn shaped(document: &mut BaseDocument, id: NodeId, text: &str) -> parley::Layout<TextBrush> {
    let mut layout = parley::Layout::new();
    let Some(mut style) = document.nodes[id].primary_styles().map(|styles| stylo_to_parley::style(id, &styles)) else {
        return layout;
    };
    style.white_space_collapse = parley::WhiteSpaceCollapse::Preserve;
    let mut fonts = document.font_ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let runs = document.layout_ctx.style_run_builder(&mut fonts, document.viewport.scale(), true);
    let mut builder = InlineBuilder::new(runs, &mut document.inline_scratch, style, CaseTransform::NONE, String::new());
    builder.push_generated_text(id.as_u64(), text);
    builder.build_into(&mut layout);
    layout.break_all_lines(None);
    layout
}

impl LayoutPassState<'_> {
    fn width_of(&mut self, id: NodeId, size: f32, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let Some((weight, family)) = self.nodes[id].primary_styles().map(|styles| {
            let font = styles.get_font();
            (font.font_weight.value(), format!("{:?}", font.font_family.families.list))
        }) else {
            return 0.0;
        };
        let key = (text.to_owned(), family, size.to_bits(), weight.to_bits());
        if let Some(width) = self.doc.held.widths.get(&key) {
            return *width;
        }
        let scale = self.doc.viewport.scale();
        let width = shaped(self.doc, id, text).full_width() / scale;
        self.doc.held.widths.insert(key, width);
        width
    }

    fn font_of(&mut self, id: NodeId) -> FieldFont {
        let Some(key) = self.nodes[id].primary_styles().map(|styles| {
            let font = styles.get_font();
            (format!("{:?}", font.font_family.families.list), font.font_weight.value().to_bits(), font.font_style != style::values::computed::FontStyle::normal())
        }) else {
            return FieldFont::PLAIN;
        };
        if let Some(font) = self.doc.held.fonts.get(&key) {
            return *font;
        }
        let layout = shaped(self.doc, id, "0");
        let run = layout.lines().next().and_then(|line| line.runs().next().map(|run| run.font().clone()));
        let font = run.and_then(|font| FieldFont::of(font.data.as_ref(), font.index)).unwrap_or(FieldFont::PLAIN);
        self.doc.held.fonts.insert(key, font);
        font
    }

    /// The size of the text in a field that `field-sizing: content` makes as large as its text.
    fn size_by_text(&mut self, id: NodeId, inputs: LayoutInput, size: f32, line: f32) -> Option<Size<f32>> {
        use taffy::{CoreStyle, ResolveOrZero};
        let node = &self.nodes[id];
        if node.primary_styles()?.get_ui().field_sizing != style::values::computed::FieldSizing::Content {
            return None;
        }
        let element = node.element_data()?;
        if &*element.name.local == "select" {
            let options = options(&self.nodes, id);
            let marked = options.iter().rev().find(|option| self.nodes[**option].attr(local_name!("selected")).is_some()).or(options.first());
            let chosen = self.doc.held.texts.get(&id).cloned().or_else(|| marked.map(|option| option_text(&self.nodes, *option))).unwrap_or_default();
            return Some(Size { width: (self.width_of(id, size, &chosen) * 64.0 - 0.01).ceil() / 64.0 + 20.0, height: self.font_of(id).letter_line(size) + 2.0 });
        }
        let input = element.text_input_data()?;
        let is_area = input.is_multiline;
        let held = input.editor.displayed_text().to_owned();
        let is_empty = held.is_empty();
        let text = if is_empty { element.attr(local_name!("placeholder")).unwrap_or_default().to_owned() } else { held };
        let arrows = if element.attr(local_name!("type")) == Some("number") { 15.0 } else { 0.0 };
        let widest = text.split('\n').fold(1.0_f32, |widest, row| widest.max(self.width_of(id, size, row)));
        let widest = (widest * 64.0 - 0.01).ceil() / 64.0 + arrows;
        let mut wide = widest;
        let mut rows = if is_area { text.split('\n').count() } else { 1 };
        if is_area && !is_empty {
            let style = self.nodes[id].layout_style();
            let sides = style.padding().resolve_or_zero(inputs.parent_size.width, resolve_calc_value) + style.border().resolve_or_zero(inputs.parent_size.width, resolve_calc_value);
            let room = compute_leaf_layout(inputs, &style, resolve_calc_value, |_, _| Size { width: widest, height: line }).size.width - sides.left - sides.right;
            let is_open = inputs.known_dimensions.width.is_none() && style.size().width.is_auto();
            drop(style);
            let around = inputs.available_space.width.into_option().filter(|_| is_open).map_or(f32::INFINITY, |width| width - sides.left - sides.right);
            let room = room.min(around);
            if room < widest {
                let document = &mut *self.doc;
                let input = document.nodes[id].element_data_mut().and_then(ElementData::text_input_data_mut)?;
                wide = room.max(0.0);
                input.set_wrap_width(Some(wide));
                let mut fonts = document.font_ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                input.editor.refresh_layout(&mut fonts, &mut document.layout_ctx);
                rows = input.editor.try_layout().map_or(rows, parley::Layout::len);
            }
        }
        Some(Size { width: wide, height: rows as f32 * line })
    }

    /// Whether nothing but its marker stands in the lines of a list item, as what floats or is positioned does not.
    pub(super) fn is_marker_alone(&self, id: NodeId) -> bool {
        let node = &self.nodes[id];
        node.element_data().is_some_and(|element| element.list_item_data.is_some() && !super::replaced::is_control(&element.name.local))
            && node.children.iter().all(|child| {
                let child = &self.nodes[*child];
                match child.primary_styles() {
                    Some(styles) => styles.get_box().float.is_floating() || styles.get_box().position.is_absolutely_positioned(),
                    None => child.text_data().is_none_or(|text| text.content.trim().is_empty()),
                }
            })
    }

    /// The box of a list item whose marker alone makes its line.
    pub(super) fn marker_layout(&mut self, id: NodeId, inputs: LayoutInput, font: Option<(f32, Option<f32>)>) -> Option<LayoutOutput> {
        let (size, line) = font?;
        let line = line.unwrap_or_else(|| self.font_of(id).normal_line(size));
        let style = self.nodes[id].layout_style();
        Some(compute_leaf_layout(inputs, &style, resolve_calc_value, |_, _| Size { width: 0.0, height: line }))
    }

    /// Lays out a form control, when the node is one that has no boxes of its own inside.
    pub(super) fn control_layout(&mut self, id: NodeId, inputs: LayoutInput, font: Option<(f32, Option<f32>)>) -> Option<LayoutOutput> {
        if self.nodes[id].children.is_empty() && self.is_marker_alone(id) {
            return self.marker_layout(id, inputs, font);
        }
        let (size, line) = font?;
        let element = self.nodes[id].element_data()?;
        let name = element.name.local.clone();
        let is_control = name == local_name!("select")
            || name == local_name!("textarea")
            || name == local_name!("progress")
            || name == local_name!("meter")
            || name == local_name!("input");
        if !is_control {
            return None;
        }
        let number = |name| element.attr(name).and_then(|value: &str| value.trim().parse::<f32>().ok());
        let shown = number(local_name!("size")).filter(|size| *size >= 1.0);
        let (rows, columns) = (number(local_name!("rows")).unwrap_or(2.0), number(local_name!("cols")).unwrap_or(20.0));
        let many = element.has_attr(local_name!("multiple"));
        let kind = element.attr(local_name!("type")).unwrap_or("text").to_ascii_lowercase();
        let button = button_text(element).unwrap_or_default().to_owned();
        let font = self.font_of(id);
        let normal = font.normal_line(size);
        // A line no higher than the letters' size gives a field the line of its font, as does a share of a height that
        // nobody knows.
        let has_no_height = inputs.parent_size.height.is_none() && self.nodes[id].primary_styles().is_some_and(|styles| {
            matches!(&styles.get_position().height, style::values::computed::Size::LengthPercentage(height) if height.0.to_length().is_none())
        });
        let field = if has_no_height { normal } else { line.filter(|line| *line > size).unwrap_or(normal) };
        let line = line.unwrap_or(normal);
        let is_mono = kind != "text" && self.width_of(id, size, "0") > size * 0.59;
        let is_native = self.nodes[id].primary_styles().is_some_and(|styles| styles.get_box().appearance != style::values::specified::Appearance::None);
        if is_native && matches!(kind.as_str(), "checkbox" | "radio") && name == local_name!("input") {
            // A box that the browser draws takes no padding, border or height from the page.
            let style = self.nodes[id].layout_style();
            use taffy::{CoreStyle, MaybeMath, MaybeResolve};
            let parent = inputs.parent_size;
            let wide = style.size().maybe_resolve(parent, resolve_calc_value).unwrap_or(Size { width: 13.0, height: 13.0 });
            let wide = match inputs.sizing_mode {
                SizingMode::InherentSize => wide.maybe_clamp(style.min_size().maybe_resolve(parent, resolve_calc_value), style.max_size().maybe_resolve(parent, resolve_calc_value)),
                SizingMode::ContentSize => wide,
            };
            let size = inputs.known_dimensions.unwrap_or(wide);
            let mut output = LayoutOutput::from_outer_size(size);
            output.baselines = Baselines { first: Some(size.height), last: Some(size.height) };
            return Some(output);
        }
        let content = match name {
            local_name!("select") => {
                let rows = shown.unwrap_or(if many { 4.0 } else { 1.0 });
                let options = options(&self.nodes, id);
                let texts: Vec<String> = options.iter().map(|option| option_text(&self.nodes, *option)).collect();
                let widest = texts.iter().fold(0.0_f32, |widest, text| widest.max(self.width_of(id, size, text)));
                if rows <= 1.0 && !is_native {
                    Size { width: widest.ceil(), height: line }
                } else if rows > 1.0 {
                    let bar = if texts.len() as f32 > rows { 15.0 } else { 0.0 };
                    Size { width: widest + 4.0 + bar, height: rows * row_height(size) }
                } else {
                    Size { width: widest.ceil() + 20.0, height: font.letter_line(size) + 2.0 }
                }
            }
            local_name!("textarea") => {
                let hides = self.nodes[id].primary_styles().is_some_and(|styles| matches!(styles.get_box().overflow_y, style::values::computed::Overflow::Hidden | style::values::computed::Overflow::Clip));
                let bar = if hides { 0.0 } else { 15.0 };
                Size { width: (columns * font.letter(size)).ceil() + bar, height: rows * line }
            }
            local_name!("progress") => Size { width: size * 10.0, height: size },
            local_name!("meter") => Size { width: size * 5.0, height: size },
            local_name!("input") => match kind.as_str() {
                "hidden" => return Some(LayoutOutput::HIDDEN),
                "checkbox" | "radio" => Size::ZERO,
                "submit" | "reset" | "button" => {
                    Size { width: self.width_of(id, size, &button), height: line }
                }
                "image" => return None,
                "range" => Size { width: 129.0, height: 16.0 },
                "color" => Size { width: 44.0, height: 23.0 },
                "file" => Size { width: size * 18.95, height: line.max(font.letter_line(size) + 6.0) },
                "date" => Size { width: (size * 8.17 + 11.4 - 0.5 - if is_mono { 0.0 } else { size * 0.56 }).round(), height: field + 2.0 },
                "time" => Size { width: (size * 6.4 + 9.7 - 0.5 - if is_mono { 0.0 } else { size * 0.44 }).round(), height: field + 2.0 },
                "month" => Size { width: (size * 10.3 + 12.7 - 0.5 - if is_mono { 0.0 } else { size * 1.06 }).round(), height: field + 2.0 },
                "week" => Size { width: (size * 9.9 + 10.0 - 0.5 - if is_mono { 0.0 } else { size * 1.12 }).round(), height: field + 2.0 },
                "datetime-local" => Size { width: (size * 13.6 + 20.7 - 0.5 - if is_mono { 0.0 } else { size * 1.44 }).round(), height: field + 2.0 },
                _ => {
                    Size { width: font.field(size, shown.unwrap_or(20.0)), height: field }
                }
            },
            _ => return None,
        };
        let is_area = name == local_name!("textarea");
        let content = self.size_by_text(id, inputs, size, if is_area { line } else { field }).unwrap_or(content);
        let style = self.nodes[id].layout_style();
        let mut output = compute_leaf_layout(inputs, &style, resolve_calc_value, |_, _| content);
        let inset = {
            use taffy::{CoreStyle, ResolveOrZero};
            style.padding().resolve_or_zero(inputs.parent_size.width, resolve_calc_value)
                + style.border().resolve_or_zero(inputs.parent_size.width, resolve_calc_value)
        };
        drop(style);
        // The text stands in the middle of the control, and the line around it meets that text.
        let has_text = match name {
            local_name!("input") => !matches!(kind.as_str(), "checkbox" | "radio" | "range" | "color"),
            _ => name == local_name!("select"),
        };
        if has_text {
            let room = output.size.height - inset.top - inset.bottom;
            let baseline = inset.top + ((room - font.letter_line(size)) / 2.0).floor() + (size * font.ascent).round();
            output.baselines = Baselines { first: Some(baseline), last: Some(baseline) };
        }
        let on_its_edge = match kind.as_str() {
            _ if name != local_name!("input") => None,
            "range" => Some(0.0),
            "color" => Some(6.0),
            _ => None,
        };
        if let Some(above) = on_its_edge {
            let baseline = Some(output.size.height - above);
            output.baselines = Baselines { first: baseline, last: baseline };
        }
        if is_area && inputs.run_mode == RunMode::PerformLayout {
            let width = (output.size.width - inset.left - inset.right).max(0.0);
            let document = &mut *self.doc;
            if let Some(input) = document.nodes[id].element_data_mut().and_then(ElementData::text_input_data_mut) {
                input.set_wrap_width(Some(width));
                let mut fonts = document.font_ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                input.editor.refresh_layout(&mut fonts, &mut document.layout_ctx);
            }
        }
        Some(output)
    }
}
