//! Where a caret can stand: the place in a text that is nearest to a point, and the box of a place.

use blitz_traits::node_id::NodeId;
use parley::{Affinity, Cluster, ClusterSide, Cursor, Selection};

use crate::held::{END, START};
use crate::node::{Node, NodeData, TextBrush, TextLayout};
use crate::{BaseDocument, BoundingRect};

type Layout = parley::Layout<TextBrush>;

/// Scripts count a text in the units of UTF-16.
pub(crate) fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The byte at which a count of units ends.
pub(crate) fn byte_at(text: &str, wanted: usize) -> usize {
    let mut units = 0;
    let mut is_there = |letter: char| {
        units += letter.len_utf16();
        units > wanted
    };
    text.char_indices().find(|(_, letter)| is_there(*letter)).map_or(text.len(), |(at, _)| at)
}

/// The byte of a layout's text that is nearest to a point in it, and whether it ends the letter there.
fn byte_near(layout: &Layout, text: &str, x: f64, y: f64) -> Option<(usize, Affinity)> {
    let scale = f64::from(layout.scale());
    let (cluster, side) = Cluster::from_point(layout, (x * scale) as f32, (y * scale) as f32)?;
    let is_start = (side == ClusterSide::Left) != cluster.is_rtl();
    let range = cluster.text_range();
    if text.get(range.start..range.end).is_some_and(|letter| letter.contains('\n')) {
        return Some((range.start, Affinity::Upstream));
    }
    Some(if is_start { (range.start, Affinity::Downstream) } else { (range.end, Affinity::Upstream) })
}

/// Where the line of a place starts or ends.
fn line_end(layout: &Layout, at: usize, side: Affinity, to_end: bool) -> (usize, Affinity) {
    let here = Selection::from_byte_index(layout, at, side);
    let there = if to_end { here.line_end(layout, false) } else { here.line_start(layout, false) };
    (there.focus().index(), if to_end { Affinity::Upstream } else { Affinity::Downstream })
}

/// How far a font's letters reach above and below the line they stand on, in whole pixels as Chrome has them.
pub(crate) fn letters(layout: &Layout, line: usize, at: usize, size: f32) -> (f64, f64) {
    let scale = layout.scale();
    let run = layout.get(line).and_then(|line| {
        let runs: Vec<_> = line.runs().collect();
        runs.iter().find(|run| run.text_range().contains(&at)).or(runs.last()).map(|run| *run.font_metrics())
    });
    let (up, down) = run.map_or((size * 0.905, size * 0.212), |metrics| (metrics.ascent / scale, metrics.descent / scale));
    (f64::from(up.round()), f64::from(down.round()))
}

/// How far down the letters at a byte stand, which `vertical-align` moves away from the baseline of their line.
pub(crate) fn baseline_at(layout: &Layout, line: usize, at: usize) -> f64 {
    let Some(line) = layout.get(line) else { return 0.0 };
    let element = parley::Cluster::from_byte_index(layout, at).map(|cluster| cluster.style().brush.id);
    let own = line.items().find_map(|item| match item {
        parley::PositionedLayoutItem::GlyphRun(run) if Some(run.style().brush.id) == element => Some(run.baseline()),
        _ => None,
    });
    f64::from(own.unwrap_or(line.metrics().baseline) / layout.scale())
}

fn side(ends_row: bool) -> Affinity {
    if ends_row { Affinity::Upstream } else { Affinity::Downstream }
}

fn caret_box(layout: &Layout, at: usize, side: Affinity, size: f32) -> BoundingRect {
    let scale = f64::from(layout.scale());
    let caret = Cursor::from_byte_index(layout, at, side).geometry(layout, 0.0);
    let middle = f64::midpoint(caret.y0, caret.y1) as f32;
    let line = layout.lines().position(|line| line.metrics().block_max_coord > middle).unwrap_or_default();
    let (up, down) = letters(layout, line, at, size);
    let baseline = baseline_at(layout, line, at);
    BoundingRect { x: caret.x0 / scale, y: baseline - up, width: 0.0, height: up + down }
}

fn size_of(node: &Node) -> f32 {
    node.primary_styles().map_or(16.0, |styles| styles.get_font().font_size.used_size().px())
}

impl BaseDocument {
    /// The place of a caret, as a node and an offset in it, that is nearest to a point of the window in a node.
    /// Says too whether it ends a row, as the start of the next row is the same place in the text.
    pub fn place_at(&self, x: f64, y: f64, within: NodeId) -> Option<(NodeId, usize, bool)> {
        let mut node = self.nodes.get(within)?;
        if node.is_non_atomic_inline() {
            node = node.inline_root_ancestor()?;
        }
        while !node.flags.is_inline_root() {
            let children = node.layout_children.borrow();
            let away = |id: &NodeId| {
                let child = self.nodes.get(*id).filter(|child| !child.is_out_of_line())?;
                let rect = self.get_client_bounding_rect(*id)?;
                // Between two boxes, the lower one is meant.
                let is_above = y >= rect.y + rect.height;
                let over = if is_above { y - rect.y - rect.height } else { (rect.y - y).max(0.0) };
                let beside = (rect.x - x).max(x - rect.x - rect.width).max(0.0);
                Some(((is_above, over, beside), child))
            };
            let nearest = children.iter().flatten().filter_map(away).min_by(|(one, _), (other, _)| one.0.cmp(&other.0).then(one.1.total_cmp(&other.1)).then(one.2.total_cmp(&other.2)));
            let Some((_, child)) = nearest else { return Some((node.id, 0, false)) };
            node = child;
        }
        let layout = text_of(node)?;
        let (left, top) = self.text_origin(node, layout);
        let found = byte_near(&layout.layout, &layout.text, x - left, y - top).and_then(|(at, side)| self.place_of_byte(layout, at, side).map(|(id, offset)| (id, offset, side == Affinity::Upstream)));
        found.or_else(|| node.is_anonymous().then_some(node.parent).unwrap_or(Some(node.id)).map(|id| (id, 0, false)))
    }

    /// Which line box holder a place is laid out in, where in its text, and the caret's box in the window.
    /// The offset in an element that is laid out as one thing is its start or its end.
    pub fn caret(&self, id: NodeId, offset: usize, ends_row: bool) -> Option<(NodeId, usize, BoundingRect)> {
        let node = self.nodes.get(id)?;
        let root = node.inline_root_ancestor()?;
        let layout = text_of(root)?;
        let at = match &node.data {
            NodeData::Text(text) => layout.offset_map.layout_offset(id.as_u64(), byte_at(&text.content, offset))?,
            _ => layout.offset_map.layout_range(id.as_u64()).map(|range| if offset == 0 { range.start } else { range.end })?,
        };
        let styled = if matches!(node.data, NodeData::Text(_)) { node.with(node.parent?) } else { node };
        let (left, top) = self.text_origin(root, layout);
        let mut rect = caret_box(&layout.layout, at, side(ends_row), size_of(styled));
        (rect.x, rect.y) = (rect.x + left, rect.y + top);
        Some((root.id, at, self.transformed(root.id, rect)))
    }

    /// Where the line of a place starts or ends.
    pub fn line_end(&self, id: NodeId, offset: usize, ends_row: bool, to_end: bool) -> Option<(NodeId, usize)> {
        let (root, at, _) = self.caret(id, offset, ends_row)?;
        let layout = text_of(self.nodes.get(root)?)?;
        let (there, affinity) = line_end(&layout.layout, at, side(ends_row), to_end);
        self.place_of_byte(layout, there, affinity)
    }

    fn place_of_byte(&self, layout: &TextLayout, at: usize, affinity: Affinity) -> Option<(NodeId, usize)> {
        let side = match affinity {
            Affinity::Upstream => parley_web::Affinity::Upstream,
            Affinity::Downstream => parley_web::Affinity::Downstream,
        };
        let (raw, source) = layout.offset_map.source_position(at, side)?;
        let id = NodeId::from_u64(raw & !(START | END));
        let node = self.nodes.get(id)?;
        let parent = node.with(node.parent?);
        // What a style makes, such as the text of `::before`, is no place of the page's tree.
        if parent.is_anonymous() {
            return parent.parent.map(|holder| (holder, 0));
        }
        if let NodeData::Text(text) = &node.data {
            return Some((id, units(&text.content[..source.min(text.content.len())])));
        }
        let index = parent.children.iter().position(|child| *child == id)?;
        Some((parent.id, index + usize::from(source > 0)))
    }

    /// Where the text that a node lays out starts in the window.
    pub(crate) fn text_origin(&self, root: &Node, layout: &TextLayout) -> (f64, f64) {
        let (x, y) = self.window_position(root);
        let inset = root.unrounded_layout();
        (x + f64::from(inset.padding.left + inset.border.left), y + f64::from(inset.padding.top + inset.border.top + layout.block_offset))
    }

    fn field(&self, id: NodeId) -> Option<(&Node, &Layout, &str, (f64, f64))> {
        let node = self.nodes.get(id)?;
        let input = node.element_data()?.text_input_data()?;
        let (x, y) = self.window_position(node);
        let inset = node.unrounded_layout();
        let scrolled = f64::from(input.scroll_offset);
        let (over, down) = if input.is_multiline { (0.0, scrolled) } else { (scrolled, 0.0) };
        let left = x + f64::from(inset.padding.left + inset.border.left) - over;
        let top = y + f64::from(inset.padding.top + inset.border.top) + node.text_input_v_centering_offset() - down;
        Some((node, input.editor.try_layout()?, input.editor.raw_text(), (left, top)))
    }

    /// The offset in a field's text that is nearest to a point of the window.
    pub fn field_at(&self, id: NodeId, x: f64, y: f64) -> Option<(usize, bool)> {
        let (_, layout, text, (left, top)) = self.field(id)?;
        byte_near(layout, text, x - left, y - top).map(|(at, side)| (units(&text[..at.min(text.len())]), side == Affinity::Upstream))
    }

    /// The caret's box in the window for an offset in a field's text.
    pub fn field_caret(&self, id: NodeId, offset: usize, ends_row: bool) -> Option<BoundingRect> {
        let (node, layout, text, (left, top)) = self.field(id)?;
        let rect = caret_box(layout, byte_at(text, offset), side(ends_row), size_of(node));
        Some(BoundingRect { x: rect.x + left, y: rect.y + top, ..rect })
    }

    /// Where the line of an offset in a field's text starts or ends.
    pub fn field_line_end(&self, id: NodeId, offset: usize, ends_row: bool, to_end: bool) -> Option<usize> {
        let (_, layout, text, _) = self.field(id)?;
        let (at, _) = line_end(layout, byte_at(text, offset), side(ends_row), to_end);
        Some(units(&text[..at.min(text.len())]))
    }
}

fn text_of(node: &Node) -> Option<&TextLayout> {
    node.element_data()?.inline_layout_data.as_deref()
}
