use crate::layout::split::Mark;
use blitz_traits::node_id::NodeId;
use markup5ever::local_name;
use parley::{FloatedBox, FontContext, InlineBox, LayoutContext, WhiteSpaceCollapse};
use style::{
    computed_values::position::T as PositionProperty,
    values::{
        computed::{Display, Float},
        specified::box_::{DisplayInside, DisplayOutside},
    },
};
use stylo_taffy::CopyStyleGetters;

use crate::{
    NodeData,
    layout::list::BULLET_FONT_FAMILY,
    layout::replaced::is_inline_box_element,
    node::{
        InlineLayoutBox, InlineLayoutBoxKind, ListItemLayout, ListItemLayoutPosition, Marker,
        TextBrush, TextLayout,
    },
    text::parley::stylo_to_parley,
};
use parley_web::{CaseTransform, InlineBuilder, InlineBuilderScratch};

type Builder<'a> = InlineBuilder<'a, TextBrush>;

/// The place of an element in its line, with the distances that Chrome raises and lowers `super` and `sub` by.
fn raised(align: parley::VerticalAlign, nodes: &crate::NodeTree, node: &crate::Node, scale: f32) -> parley::VerticalAlign {
    let parts = match align.shift {
        parley::BaselineShift::Sub => -5.0,
        parley::BaselineShift::Super => 3.0,
        _ => return align,
    };
    let size = node.parent.and_then(|id| nodes[id].primary_styles()).map_or(16.0, |styles| styles.get_font().font_size.used_size().px());
    parley::VerticalAlign::new(align.alignment, parley::BaselineShift::Length((size / parts + f32::signum(parts)) * scale))
}

/// Whether nothing is in an element whose lines are of another height than those around it.
fn is_bare(nodes: &crate::NodeTree, node: &crate::Node) -> bool {
    let has_none = node.children.is_empty() && node.before().is_none() && node.after().is_none();
    let size = |node: &crate::Node| node.primary_styles().map(|styles| (styles.get_font().font_size.used_size(), styles.get_font().line_height.clone()));
    has_none && node.parent.is_some_and(|parent| size(&nodes[parent]) != size(node))
}

/// Whether a line breaks beside an element's edge: not between the edge and what it is the edge of, and outside of it
/// where the text breaks, or at a box.
fn breaks_at_edge(at: parley::LineBreakContext, is_in_words: bool) -> Option<bool> {
    let [before, inner, after, after_break] = parley_web::EDGE_JOINERS;
    let (one, other) = (at.before, at.after);
    if one == inner || other == inner || one == before || [after, after_break].contains(&other) {
        return Some(false);
    }
    let is_outside = [after, after_break].contains(&one) || other == before;
    let is_break = is_in_words || one == after_break || [one, other].contains(&parley_web::INLINE_BOX_CHAR) || [' ', '-'].contains(&one);
    is_outside.then_some(is_break)
}

/// Breaks lines as Chrome does.
static BREAKS: &parley::LineBreakOverrideFn = &(breaks as fn(parley::LineBreakContext) -> Option<bool>);

fn breaks(at: parley::LineBreakContext) -> Option<bool> {
    breaks_at_edge(at, false).or_else(|| parley::CHROMIUM_LINE_BREAK_OVERRIDE(at))
}

/// The same for a text that may break inside its words, which the table of Chrome's pairs knows nothing of.
static BREAKS_IN_WORDS: &parley::LineBreakOverrideFn = &(breaks_in_words as fn(parley::LineBreakContext) -> Option<bool>);

fn breaks_in_words(at: parley::LineBreakContext) -> Option<bool> {
    let is_word = at.before != ' ' && at.after != ' ' && (at.before.is_ascii_alphanumeric() || at.after.is_ascii_alphanumeric());
    breaks_at_edge(at, true).or_else(|| if is_word { None } else { parley::CHROMIUM_LINE_BREAK_OVERRIDE(at) })
}

fn has_breaks_in_words(style: &parley::TextStyle<'_, '_, impl parley::Brush>) -> bool {
    style.word_break == parley::WordBreak::BreakAll || style.line_break == parley::LineBreak::Anywhere
}

pub(crate) fn build_inline_layout_into(
    nodes: &crate::NodeTree,
    layout_ctx: &mut LayoutContext<TextBrush>,
    font_ctx: &mut FontContext,
    inline_scratch: &mut InlineBuilderScratch,
    text_layout: &mut TextLayout,
    scale: f32,
    inline_context_root_node_id: NodeId,
) {
    // Get the inline context's root node's text styles
    let root_node = &nodes[inline_context_root_node_id];
    let root_node_style = root_node.primary_styles().or_else(|| {
        root_node
            .parent
            .and_then(|parent_id| nodes[parent_id].primary_styles())
    });

    let parley_style = root_node_style
        .as_ref()
        .map(|s| stylo_to_parley::style(inline_context_root_node_id, s))
        .unwrap_or_else(|| parley::TextStyle {
            white_space_collapse: WhiteSpaceCollapse::Collapse,
            ..Default::default()
        });

    let is_in_words = has_breaks_in_words(&parley_style);
    let text_transform = root_node_style
        .as_deref()
        .map(|s| stylo_to_parley::case_transform(s))
        .unwrap_or(CaseTransform::NONE);

    let font_size = root_node_style.as_deref().map_or(16.0, |s| s.get_font().font_size.used_size().px());
    let runs = layout_ctx.style_run_builder(font_ctx, scale, true);
    let mut builder = InlineBuilder::new(
        runs,
        inline_scratch,
        parley_style,
        text_transform,
        std::mem::take(&mut text_layout.text),
    );
    builder.set_line_break_override(Some(if is_in_words { BREAKS_IN_WORDS } else { BREAKS }));
    if let Some(style) = root_node_style.as_deref() {
        builder.set_base_direction(stylo_to_parley::base_direction(
            style.clone_direction(),
            style.clone_unicode_bidi(),
        ));
    }

    // Render position-inside list items
    if let Some(ListItemLayout {
        marker,
        position: ListItemLayoutPosition::Inside,
        ..
    }) = root_node
        .element_data()
        .and_then(|el| el.list_item_data.as_deref())
    {
        let marker_id = inline_context_root_node_id.as_u64();
        match marker {
            Marker::Char(char) if crate::held::mark_width(*char, font_size).is_some() => {
                let width = crate::held::mark_width(*char, font_size).unwrap_or_default() * scale;
                let id = marker_id | crate::held::START;
                builder.push_edge(InlineBox { id, index: 0, width, height: 0.0, baseline: None, vertical_align: Default::default() }, false);
            }
            // Bullet glyphs live in the bundled bullet font. The position-outside
            // path already asks for it; without the same span here a marker like
            // disclosure-closed (U+25B8) falls back to the element's own font and
            // renders as a missing glyph.
            Marker::Char(char) => {
                builder.push_modified_span(
                    [parley::StyleProperty::FontFamily(BULLET_FONT_FAMILY.into())],
                    CaseTransform::NONE,
                );
                builder.push_generated_text(marker_id, &format!("{char} "));
                builder.pop_span();
            }
            Marker::String(str) => builder.push_generated_text(marker_id, str),
        }
    };
    // The marker is a separate box, so words in the content don't continue from it.
    builder.push_word_boundary();
    let boxes = &mut text_layout.boxes;
    boxes.clear();

    build_inline_children(&mut builder, boxes, nodes, root_node, scale);
    if let Some(text) = root_node.lost_image_text().filter(|text| !text.is_empty()) {
        builder.push_generated_text(inline_context_root_node_id.as_u64(), text);
    } else if builder.text().is_empty() && root_node.places.is_empty() && crate::held::has_own_line(root_node) {
        builder.push_line_break(inline_context_root_node_id.as_u64());
    }

    let (text, offset_map) = builder.build_into(&mut text_layout.layout);
    // A box stands after the space that was before it, when what follows kept that space.
    for one in boxes.iter_mut() {
        if one.kind == (InlineLayoutBoxKind::Absolute { has_space: true }) && text[one.text_index..].starts_with(' ') {
            one.text_index += 1;
        }
    }
    text_layout.text = text;
    text_layout.offset_map = offset_map;
    return;

    fn edge(node: &crate::Node, width: f32, at: u64, scale: f32) -> InlineBox {
        InlineBox {
            id: node.id.as_u64() | at,
            index: 0,
            width: width * scale,
            height: 0.0,
            baseline: None,
            vertical_align: Default::default(),
        }
    }

    /// Starts the letters of an inline element, with the room at its start when it `starts` here.
    fn open_element(builder: &mut Builder, nodes: &crate::NodeTree, node: &crate::Node, scale: f32, starts: bool) {
        let styles = node.primary_styles();
        let styles = styles.as_ref();
        let mut style = styles.map(|s| stylo_to_parley::style(node.id, s)).unwrap_or_else(|| parley::TextStyle {
            white_space_collapse: WhiteSpaceCollapse::Collapse,
            ..Default::default()
        });
        style.vertical_align = raised(style.vertical_align, nodes, node, scale);
        if has_breaks_in_words(&style) {
            builder.set_line_break_override(Some(BREAKS_IN_WORDS));
        }
        builder.push_span(style, styles.map(|s| stylo_to_parley::case_transform(s)).unwrap_or(CaseTransform::NONE));
        let (start, _) = crate::held::edges(node);
        // An element gives its line its own height, also when it holds no letter.
        if starts && start != 0.0 || node.is_split() || is_bare(nodes, node) {
            builder.push_edge(edge(node, if starts { start } else { 0.0 }, crate::held::START, scale), false);
        }
    }

    /// Ends the letters of an inline element, with the room at its end.
    fn close_element(builder: &mut Builder, node: &crate::Node, scale: f32) {
        let (_, end) = crate::held::edges(node);
        if end != 0.0 {
            builder.push_edge(edge(node, end, crate::held::END, scale), true);
        }
        builder.pop_span();
    }

    fn build_inline_children(
        builder: &mut Builder,
        boxes: &mut Vec<InlineLayoutBox>,
        nodes: &crate::NodeTree,
        node: &crate::Node,
        builder_scale: f32,
    ) {
        if let Some(before_id) = node.before() {
            build_inline_layout_recursive(builder, boxes, nodes, before_id, builder_scale);
        }
        let mut places = node.places.iter().peekable();
        let mut open = 0;
        let mut pass = |builder: &mut Builder, at: usize| {
            while let Some(place) = places.next_if(|place| place.at <= at) {
                let element = &nodes[place.element];
                if place.mark == Mark::End {
                    close_element(builder, element, builder_scale);
                    open -= 1;
                } else {
                    open_element(builder, nodes, element, builder_scale, place.mark == Mark::Start);
                    open += 1;
                }
            }
            open
        };
        for (at, &child_id) in node.children.iter().enumerate() {
            pass(builder, at);
            build_inline_layout_recursive(builder, boxes, nodes, child_id, builder_scale);
        }
        // What a block interrupts has no end here.
        for _ in 0..pass(builder, usize::MAX) {
            builder.pop_span();
        }
        if let Some(after_id) = node.after() {
            build_inline_layout_recursive(builder, boxes, nodes, after_id, builder_scale);
        }
    }

    fn build_inline_layout_recursive(
        builder: &mut Builder,
        boxes: &mut Vec<InlineLayoutBox>,
        nodes: &crate::NodeTree,
        node_id: NodeId,
        builder_scale: f32,
    ) {
        let node = &nodes[node_id];

        let style = node.primary_styles();
        let style = style.as_ref();

        let text_transform = style
            .map(|s| stylo_to_parley::case_transform(s))
            .unwrap_or(CaseTransform::NONE);

        match &node.data {
            NodeData::Element(element_data) | NodeData::AnonymousBlock(element_data) => {
                // if the input type is hidden, hide it
                if *element_data.name.local == *"input" {
                    if let Some("hidden") = element_data.attr(local_name!("type")) {
                        return;
                    }
                }

                let display = node.display_in_place().unwrap_or(Display::inline());
                let tag_name = &element_data.name.local;
                match (display.outside(), display.inside()) {
                    (DisplayOutside::None, DisplayInside::None) => {}
                    (DisplayOutside::None, DisplayInside::Contents) => {
                        let properties = style.map(|s| {
                            [
                                parley::StyleProperty::WhiteSpaceCollapse(
                                    stylo_to_parley::white_space_collapse(
                                        s.clone_white_space_collapse(),
                                    ),
                                ),
                                parley::StyleProperty::TextWrapMode(
                                    stylo_to_parley::text_wrap_mode(s.clone_text_wrap_mode()),
                                ),
                                parley::StyleProperty::CollapsedSpace(
                                    stylo_to_parley::collapsed_space(s.clone_text_transform()),
                                ),
                            ]
                        });
                        builder
                            .push_modified_span(properties.into_iter().flatten(), text_transform);
                        build_inline_children(builder, boxes, nodes, node, builder_scale);
                        builder.pop_span();
                    }
                    (DisplayOutside::Inline, DisplayInside::Flow)
                        if !is_inline_box_element(tag_name) =>
                    {
                        if *tag_name == local_name!("br") {
                            // TODO: update span id for br spans
                            builder.push_line_break(node_id.as_u64());
                        } else {
                            open_element(builder, nodes, node, builder_scale, true);
                            build_inline_children(builder, boxes, nodes, node, builder_scale);
                            close_element(builder, node, builder_scale);
                        }
                    }
                    (_, _) => {
                        let id = node_id.as_u64();
                        let position = style
                            .map(|s| s.clone_position())
                            .unwrap_or(PositionProperty::Static);
                        let float = style.map(|s| s.clone_float()).unwrap_or(Float::None);
                        let (kind, text_index) = if position.is_absolutely_positioned() {
                            let has_space = builder.has_pending_whitespace();
                            (
                                InlineLayoutBoxKind::Absolute { has_space },
                                builder.push_out_of_flow_box(id),
                            )
                        } else if cfg!(feature = "floats") && float.is_floating() {
                            let floated_box = FloatedBox { id, index: 0 };
                            (
                                InlineLayoutBoxKind::Floated,
                                builder.push_floated_box(id, floated_box),
                            )
                        } else {
                            let inline_box = InlineBox {
                                id,
                                index: 0,
                                width: 0.0,
                                height: 0.0,
                                baseline: None,
                                vertical_align: style
                                    .map(|s| raised(stylo_to_parley::vertical_align(s), nodes, node, builder_scale))
                                    .unwrap_or_default(),
                            };
                            (
                                InlineLayoutBoxKind::Inline,
                                builder.push_inline_box(id, inline_box),
                            )
                        };
                        boxes.push(InlineLayoutBox {
                            node_id,
                            text_index,
                            kind,
                        });
                    }
                };
            }
            NodeData::Text(data) => {
                crate::held::lays_out(&data.content);
                let is_last = || crate::held::ends_its_line(node);
                let trimmed = data.content.trim_end_matches([' ', '\n', '\t', '\r', '\x0c']);
                let text = if trimmed.len() < data.content.len() && is_last() { trimmed } else { &data.content };
                builder.push_text(node_id.as_u64(), text);
            }
            NodeData::Comment { .. } => {
                // node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            }
            NodeData::Document(_) => unreachable!(),
        }
    }
}
